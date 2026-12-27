//! A computer whose dial failed waits before the next one, minutes in the end; `redial` ends that wait.

use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs};
use orbiters_link::{device_id_of, Background, Bind, Config, Handlers, PeerPath};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn a_waiting_dial_is_made_at_once_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let board = MemoryBoard::new();
    let id = |seed: u8| device_id_of(&[seed; 32]);
    let start = |seed: u8, peer: u8| {
        let mut config = Config::new([seed; 32], dir.path().join(seed.to_string()));
        config.bind = Bind::Loopback;
        config.lan_discovery = false;
        config.port_mapping = false;
        config.publish_interval = Duration::from_millis(200);
        // Longer than this test: only `redial` can end the wait.
        config.redial_after = Duration::from_secs(120);
        Background::start(config, MemoryPeers::new([id(peer)]), board.device(id(seed)), Arc::new(NoBlobs), Arc::new(FixedCost::default()), Handlers::new()).unwrap()
    };
    let a = start(1, 2);
    let linked = || matches!(a.status().borrow().peers.get(&id(2)), Some(PeerPath::Direct { .. }));
    let redial = a.redial();
    a.maintain_peers(&[], &[]);
    let until = Instant::now() + Duration::from_secs(30);
    while a.status().borrow().peers.get(&id(2)) != Some(&PeerPath::Unreachable) {
        assert!(Instant::now() < until, "the first dial did not fail");
        std::thread::sleep(Duration::from_millis(20));
    }
    // The other computer can be reached now, and does not dial by itself.
    let _b = start(2, 1);
    let until = Instant::now() + Duration::from_secs(20);
    while board.payload(&id(2)).is_none() {
        assert!(Instant::now() < until, "no address published");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(400));
    assert!(!linked(), "still waiting");
    let asked = Instant::now();
    redial();
    while !linked() {
        assert!(asked.elapsed() < Duration::from_secs(60), "the wait was not ended");
        std::thread::sleep(Duration::from_millis(20));
    }
}
