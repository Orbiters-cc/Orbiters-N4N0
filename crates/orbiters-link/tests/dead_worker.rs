//! The runtime of a [`Background`] has one worker, which alone polls the sockets and the timers: once it is gone, a request's
//! own timeout never ends. Found, said, and let go of (batch 1239).

use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs};
use orbiters_link::{device_id_of, wire, Background, Bind, Config, FetchReason, Handlers, LinkError, PeerPath, Reply};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn alone(dir: &std::path::Path, seed: u8) -> Arc<Background> {
    with(dir, seed, &MemoryBoard::new(), &[])
}

fn with(dir: &std::path::Path, seed: u8, board: &Arc<MemoryBoard>, peers: &[u8]) -> Arc<Background> {
    let mut config = Config::new([seed; 32], dir.join(seed.to_string()));
    config.bind = Bind::Loopback;
    config.lan_discovery = false;
    config.port_mapping = false;
    let id = device_id_of(&[seed; 32]);
    Arc::new(Background::start(config, MemoryPeers::new(peers.iter().map(|p| device_id_of(&[*p; 32]))), board.device(id), Arc::new(NoBlobs), Arc::new(FixedCost::default()), Handlers::new()).unwrap())
}

/// One at a time: the second closes the event queues made while it starts its link, which must be its own alone.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `own_end`: whether what waits may have ended before the look (its thread met the closed queue itself).
fn ends_what_waits(link: &Arc<Background>, own_end: bool) {
    let waiting = link.clone();
    let waits = std::thread::spawn(move || waiting.try_block_on(|_| async { tokio::time::timeout(Duration::from_secs(1), std::future::pending::<()>()).await }));
    std::thread::sleep(Duration::from_millis(2500));
    assert!(own_end || !waits.is_finished(), "its own timeout does not end it: that is the fault");
    assert!(!link.alive(Duration::from_secs(1)) && link.died());
    assert!(matches!(waits.join().unwrap(), Err(LinkError::Stopped)));
    assert!(matches!(link.try_block_on(|l| async { l.id() }), Err(LinkError::Stopped)));
}

#[test]
fn a_worker_that_is_gone_is_found_and_nothing_waits_on_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let link = alone(dir.path(), 1);
    assert!(link.alive(Duration::from_secs(5)) && !link.died());
    link.spawn(async {
        loop {
            std::thread::park();
        }
    });
    ends_what_waits(&link, false);
    let began = Instant::now();
    drop(link);
    assert!(began.elapsed() < Duration::from_secs(2), "dropped without the polite end");
}

/// The device that came back without a goodbye is let in at once, whoever dialled the connection it lost: the other one held on
/// to that until it was found idle, half a minute later, and closed every new one meanwhile. And what the other one asks anew
/// (a picture) reaches it: its dials went to the address of the link that died, for as long as one of its connections was held.
#[test]
fn a_device_whose_link_died_is_let_in_again_at_once() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let board = MemoryBoard::new();
    // The one that stays has the lower id and dialled: the connection it would keep.
    let (stays, dies) = if device_id_of(&[1; 32]).as_bytes() < device_id_of(&[2; 32]).as_bytes() { (1, 2) } else { (2, 1) };
    let (ids, idd) = (device_id_of(&[stays; 32]), device_id_of(&[dies; 32]));
    let staying = with(dir.path(), stays, &board, &[dies]);
    let dying = with(dir.path(), dies, &board, &[stays]);
    let published = Instant::now();
    while !matches!(staying.block_on(|l| l.call(idd, wire::PING, &[])), Ok(Reply::Ok(_))) {
        assert!(published.elapsed() < Duration::from_secs(20));
    }
    let dials = |wait: u64| staying.block_on(|l| async move { tokio::time::timeout(Duration::from_millis(wait), l.dial_again_for_tests(idd, wire::ALPN_BLOBS)).await.is_ok_and(|r| r.is_ok()) });
    assert!(dials(5000));
    std::thread::sleep(Duration::from_millis(3500));
    dying.spawn(async {
        loop {
            std::thread::park();
        }
    });
    drop(dying);
    let back = with(dir.path(), dies, &board, &[stays]);
    let began = Instant::now();
    while !matches!(back.block_on(|l| l.call(ids, wire::PING, &[])), Ok(Reply::Ok(_))) {
        assert!(began.elapsed() < Duration::from_secs(8), "refused for the connection that died");
        std::thread::sleep(Duration::from_millis(100));
    }
    let began = Instant::now();
    while !dials(1000) {
        assert!(began.elapsed() < Duration::from_secs(3), "dialled where nobody is any more");
    }
}

/// A device has a connection for requests and one for files. When it died and came back, the old one for files is noticed dead
/// later than the new one for requests is up: what it says then is not the device's state (a phone showed "you are away from it"
/// of a computer it was connected to, for as long as the connection held).
#[test]
fn a_device_that_came_back_stays_connected_while_its_old_connections_end() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let board = MemoryBoard::new();
    let peer = device_id_of(&[4; 32]);
    let phone = with(dir.path(), 3, &board, &[4]);
    let computer = with(dir.path(), 4, &board, &[3]);
    let up = |phone: &Background| matches!(phone.block_on(|l| l.call(peer, wire::PING, &[])), Ok(Reply::Ok(_)));
    let began = Instant::now();
    while !up(&phone) {
        assert!(began.elapsed() < Duration::from_secs(20));
    }
    assert!(phone.block_on(|l| l.fetch_blob(peer, [9; 32], FetchReason::Asked)).is_err(), "it has no files");
    assert_eq!(phone.block_on(|l| async { l.connections(peer) }), 2, "one for requests, one for files");
    std::thread::sleep(Duration::from_millis(3500));
    computer.spawn(async {
        loop {
            std::thread::park();
        }
    });
    drop(computer);
    let back = with(dir.path(), 4, &board, &[3]);
    let began = Instant::now();
    while !matches!(back.block_on(|l| l.call(device_id_of(&[3; 32]), wire::PING, &[])), Ok(Reply::Ok(_))) {
        assert!(began.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(100));
    }
    // A file asked for now is answered over a new connection, not waited for on the dead one.
    let asked = Instant::now();
    assert!(phone.block_on(|l| l.fetch_blob(peer, [9; 32], FetchReason::Asked)).is_err(), "it has no files");
    assert!(asked.elapsed() < Duration::from_secs(5), "waited {:?} on the connection that died", asked.elapsed());
    // Longer than a dead connection is held (30 s idle).
    let (began, mut status) = (Instant::now(), phone.status());
    std::thread::sleep(Duration::from_secs(1));
    while began.elapsed() < Duration::from_secs(35) {
        let path = status.borrow_and_update().peers.get(&peer).copied();
        assert!(matches!(path, Some(PeerPath::Direct { .. })), "{path:?} after {:?}, and a request gets through: {}", began.elapsed(), up(&phone));
        std::thread::sleep(Duration::from_millis(100));
    }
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
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let before = queues();
    let link = alone(dir.path(), 9);
    let made: Vec<i32> = queues().difference(&before).copied().collect();
    assert!(!made.is_empty());
    made.iter().for_each(|fd| assert_eq!(unsafe { close(*fd) }, 0));
    // A worker asleep in the queue is woken by its close.
    std::thread::sleep(Duration::from_millis(500));
    ends_what_waits(&link, true);
    // Nothing that uses it may end its caller.
    link.spawn(async {});
    link.peers_changed();
    link.maintain_peers(&[], &[]);
    // Its descriptors may be another's by now: left as they are.
    std::mem::forget(link);
}
