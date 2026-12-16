//! Waiting for a program this process started, never without an end.

use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

/// Waits for `child` for at most `limit`: past it, the child is ended and waited for, and the wait fails.
pub fn wait_until(child: &mut Child, limit: Duration) -> Result<ExitStatus, String> {
    let until = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() >= until => {
                end(child);
                return Err(format!("no answer within {} s", limit.as_secs())); // i18n: not shown (a caller that shows it has its own words)
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                end(child);
                return Err(e.to_string());
            }
        }
    }
}

/// Ends `child` and reaps it. A kill the system took ends the program for certain: it is waited for, however long the
/// system takes to tear it down on a loaded machine (two seconds were not always enough, and the program was left unreaped).
/// A kill that failed never leads to a wait without end: a moment at most.
fn end(child: &mut Child) {
    if child.kill().is_ok() {
        let _ = child.wait();
        return;
    }
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short program of this system's, and one that takes half a minute.
    fn programs() -> (std::process::Command, std::process::Command) {
        let (quick, slow) = if cfg!(windows) { (["cmd.exe", "/C", "exit 0"], ["ping.exe", "-n", "30"]) } else { (["/bin/sh", "-c", "exit 0"], ["/bin/sh", "-c", "sleep 30"]) };
        let make = |a: [&str; 3]| {
            let mut c = std::process::Command::new(a[0]);
            c.args(&a[1..]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            c
        };
        let mut slow = make(slow);
        if cfg!(windows) {
            slow.arg("127.0.0.1");
        }
        (make(quick), slow)
    }

    #[test]
    fn a_program_that_hangs_is_ended_at_its_limit_and_one_that_ends_is_told() {
        let (mut quick, mut slow) = programs();
        assert!(wait_until(&mut quick.spawn().unwrap(), Duration::from_secs(20)).unwrap().success());
        let mut child = slow.spawn().unwrap();
        let begun = Instant::now();
        assert!(wait_until(&mut child, Duration::from_millis(300)).is_err());
        assert!(begun.elapsed() < Duration::from_secs(10));
        assert!(child.try_wait().unwrap().is_some(), "ended and reaped");
    }
}
