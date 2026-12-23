//! Threads started without `std::thread::spawn`, which panics when Windows refuses one (its memory or its handles used up):
//! the panic takes the thread that asked, with all it was doing. Production 12-23 (0.3.17-nightly.48): `ctl-local`, the thread
//! eleven of the service's loops share.

/// Runs `f` on a thread of its own named `name`. False when it could not be started: the log says so, `f` is not run.
#[track_caller]
pub fn start(name: &'static str, f: impl FnOnce() + Send + 'static) -> bool {
    started(std::thread::Builder::new().name(name.into()).spawn(f))
}

#[track_caller]
fn started<T>(spawned: std::io::Result<T>) -> bool {
    use crate::app_log::OrLog as _;
    let ok = spawned.is_ok();
    spawned.or_log("a thread could not be started"); // i18n: not shown (the log)
    ok
}

/// What std says as `std::thread::spawn` panics, without what is this run's: the system's error code. None for any other
/// panic (its words may hold anything).
pub(crate) fn refused(message: &str) -> Option<String> {
    let rest = message.strip_prefix("failed to spawn thread: Os { code: ")?; // i18n: not shown (std's own words)
    let code: i32 = rest.split(',').next()?.trim().parse().ok()?;
    Some(format!("failed to spawn thread (os {code})")) // i18n: not shown (a report)
}

#[test]
fn a_thread_runs_or_is_said_not_to() {
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(start("a-test", move || tx.send(std::thread::current().name().map(str::to_string)).unwrap()));
    assert_eq!(rx.recv().unwrap().as_deref(), Some("a-test"));
    assert!(!started::<()>(Err(std::io::Error::from_raw_os_error(8))), "refused: said, no panic");
}

#[test]
fn a_refused_thread_is_reported_with_its_code_and_nothing_else_is() {
    let error = std::io::Error::from_raw_os_error(1455);
    let said = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Err::<(), _>(error).expect("failed to spawn thread"))).unwrap_err();
    let said = said.downcast_ref::<String>().unwrap();
    assert_eq!(refused(said).as_deref(), Some("failed to spawn thread (os 1455)"));
    assert_eq!(refused("no file C:\\Users\\someone"), None);
}
