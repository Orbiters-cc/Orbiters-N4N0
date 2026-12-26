//! The runtime of a [`Background`] has one worker, which alone polls the sockets and the timers: once it is gone, a request's
//! own timeout never ends. Found, said, and let go of (batch 1239).

use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs};
use orbiters_link::{device_id_of, Background, Bind, Config, Handlers, LinkError};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn alone(dir: &std::path::Path, seed: u8) -> Arc<Background> {
    let mut config = Config::new([seed; 32], dir.join(seed.to_string()));
    config.bind = Bind::Loopback;
    config.lan_discovery = false;
    config.port_mapping = false;
    let id = device_id_of(&[seed; 32]);
    Arc::new(Background::start(config, MemoryPeers::new([]), MemoryBoard::new().device(id), Arc::new(NoBlobs), Arc::new(FixedCost::default()), Handlers::new()).unwrap())
}

fn ends_what_waits(link: &Arc<Background>) {
    let waiting = link.clone();
    let waits = std::thread::spawn(move || waiting.try_block_on(|_| async { tokio::time::timeout(Duration::from_secs(1), std::future::pending::<()>()).await }));
    std::thread::sleep(Duration::from_millis(2500));
    assert!(!waits.is_finished(), "its own timeout does not end it: that is the fault");
    assert!(!link.alive(Duration::from_secs(1)) && link.died());
    assert!(matches!(waits.join().unwrap(), Err(LinkError::Stopped)));
    assert!(matches!(link.try_block_on(|l| async { l.id() }), Err(LinkError::Stopped)));
}

#[test]
fn a_worker_that_is_gone_is_found_and_nothing_waits_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let link = alone(dir.path(), 1);
    assert!(link.alive(Duration::from_secs(5)) && !link.died());
    link.spawn(async {
        loop {
            std::thread::park();
        }
    });
    ends_what_waits(&link);
    let began = Instant::now();
    drop(link);
    assert!(began.elapsed() < Duration::from_secs(2), "dropped without the polite end");
}

/// The real fault: the event queue of the runtime closed under it. tokio ends the whole process then in a build with debug
/// assertions, so it runs only without them:
/// `cargo test -p orbiters-link --test dead_worker --config 'profile.dev.debug-assertions=false'`.
#[cfg(all(target_os = "macos", not(debug_assertions)))]
#[test]
fn a_closed_event_queue_is_found() {
    use std::collections::BTreeSet;
    // The kinds of descriptors as the system tells them (`proc_info.h`): 5 is a kqueue.
    let queues = || -> BTreeSet<i32> {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Fd(i32, u32);
        unsafe extern "C" {
            fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut std::ffi::c_void, size: i32) -> i32;
        }
        let mut all = vec![Fd(0, 0); 4096];
        let size = std::mem::size_of::<Fd>();
        let got = unsafe { proc_pidinfo(std::process::id() as i32, 1, 0, all.as_mut_ptr().cast(), (all.len() * size) as i32) };
        all[..got.max(0) as usize / size].iter().filter(|f| f.1 == 5).map(|f| f.0).collect()
    };
    unsafe extern "C" {
        fn close(fd: i32) -> i32;
    }
    let dir = tempfile::tempdir().unwrap();
    let before = queues();
    let link = alone(dir.path(), 9);
    let made: Vec<i32> = queues().difference(&before).copied().collect();
    assert!(!made.is_empty());
    made.iter().for_each(|fd| assert_eq!(unsafe { close(*fd) }, 0));
    // A worker asleep in the queue is woken by its close.
    std::thread::sleep(Duration::from_millis(500));
    ends_what_waits(&link);
    // Its descriptors may be another's by now: left as they are.
    std::mem::forget(link);
}
