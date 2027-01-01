//! Starting a program whose file somebody has for themselves: an antivirus that looks at one has Windows answer "access denied" or "in use by
//! another process" for seconds (production 60064, 60607, 60657). It is asked again until the file is free.

use std::io;
use std::time::{Duration, Instant};

/// How long a program is asked of Windows again.
pub const FREE_WITHIN: Duration = Duration::from_secs(10);
/// How often.
const AGAIN: Duration = Duration::from_millis(250);

/// Whether the system would not start a program because its file is somebody else's for now, or not to be run: nothing tells the two apart but
/// asking again.
pub fn in_use(e: &io::Error) -> bool {
    /// `ERROR_SHARING_VIOLATION`.
    const IN_USE: i32 = 32;
    e.kind() == io::ErrorKind::PermissionDenied || cfg!(windows) && e.raw_os_error() == Some(IN_USE)
}

/// What `start` comes to, asked again for `within` while the file is [`in_use`] and for as long as it `goes_on`; and how long it was refused.
pub fn when_free<T>(within: Duration, goes_on: impl Fn() -> bool, mut start: impl FnMut() -> io::Result<T>) -> (io::Result<T>, Duration) {
    let (begun, mut refused) = (Instant::now(), Duration::ZERO);
    loop {
        match start() {
            Err(e) if in_use(&e) => {
                refused = begun.elapsed();
                if refused >= within || !goes_on() {
                    return (Err(e), refused);
                }
                std::thread::sleep(AGAIN.min(within - refused));
            }
            started => return (started, refused),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_asked_for_again_until_it_is_free_and_no_longer() {
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        let mut asked = 0;
        let (started, refused) = when_free(FREE_WITHIN, || true, || {
            asked += 1;
            if asked < 3 { Err(denied()) } else { Ok(asked) }
        });
        assert!(started.unwrap() == 3 && refused >= AGAIN, "free at the third time");
        let (refusal, refused) = when_free(Duration::from_millis(300), || true, || Err::<(), _>(denied()));
        assert!(refusal.is_err() && refused >= Duration::from_millis(300) && refused < Duration::from_secs(5), "{refused:?}");
        let mut asked = 0;
        let (refusal, _) = when_free(FREE_WITHIN, || false, || { asked += 1; Err::<(), _>(denied()) });
        assert!(refusal.is_err() && asked == 1, "the app quits");
        let mut asked = 0;
        let (refusal, refused) = when_free(FREE_WITHIN, || true, || { asked += 1; Err::<(), _>(io::Error::from(io::ErrorKind::NotFound)) });
        assert!(refusal.is_err() && asked == 1 && refused.is_zero(), "one that is not there is not waited for");
    }
}
