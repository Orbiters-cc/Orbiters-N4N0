//! The connections of the routes that run (TCP, [`orbiters_n4n0_core::routes::wire`]): one that calls keeps calling until it is answered,
//! one that waits takes a few callers. A caller is a thread that reads and one that writes, both asleep while nothing passes; one that
//! reads too slowly loses messages, and holds up nobody else's.

use orbiters_core::locks::*;
use orbiters_core::osc::no_network_listening;
use orbiters_n4n0_core::routes::wire::{packed, Cutter, Line};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Callers of one port at once.
const CALLERS: usize = 8;
/// Messages that wait for one of them.
const WAITS: usize = 1_024;
/// How long a call rings, how long until the next (doubling), and how long one that takes nothing is waited for.
const RINGS: Duration = Duration::from_secs(3);
const AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(10)];
const WRITES: Duration = Duration::from_secs(5);

/// A packet that arrived, and whose.
pub(super) type Takes = Arc<dyn Fn(Ipv4Addr, &[u8]) + Send + Sync>;

struct Peer {
    id: u64,
    to: SyncSender<Vec<u8>>,
    /// Shared, never copied: a program started at that moment would keep the connection up ([`orbiters_core::osc::OscService`]).
    stream: Arc<TcpStream>,
}

struct State {
    /// How it speaks until the other side is heard to.
    slip: AtomicBool,
    peers: Mutex<Vec<Peer>>,
    next: AtomicU64,
    stop: AtomicBool,
    /// Rung to end a wait between two calls.
    bell: (Mutex<()>, Condvar),
    takes: Takes,
}

pub(super) struct Wired {
    state: Arc<State>,
    others: bool,
    /// Where it waits for calls, and its thread; a caller's thread ends by itself.
    waits: Option<(SocketAddr, JoinHandle<()>)>,
}

impl Wired {
    pub(super) fn open(line: Line, slip: bool, others: bool, takes: Takes) -> std::io::Result<Wired> {
        let state = Arc::new(State { slip: AtomicBool::new(slip), peers: Mutex::default(), next: AtomicU64::new(1), stop: AtomicBool::new(false), bell: Default::default(), takes });
        let mine = state.clone();
        let thread = std::thread::Builder::new().name("osc-route-tcp".into());
        let waits = match line.to {
            Some(ip) => {
                thread.spawn(move || mine.calls(SocketAddr::from((ip, line.port))))?;
                None
            }
            None => {
                let here = SocketAddr::from((Ipv4Addr::LOCALHOST, line.port));
                let ip = if others && !no_network_listening() { Ipv4Addr::UNSPECIFIED } else { Ipv4Addr::LOCALHOST };
                let listener = TcpListener::bind((ip, line.port))?;
                Some((here, thread.spawn(move || mine.answers(&listener, others))?))
            }
        };
        Ok(Wired { state, others, waits })
    }

    pub(super) fn others(&self) -> bool {
        self.others
    }

    pub(super) fn speaks(&self, slip: bool) {
        self.state.slip.store(slip, Ordering::Relaxed);
    }

    /// Whether anyone is at the other end.
    pub(super) fn there(&self) -> bool {
        !self.state.peers.locked().is_empty()
    }

    pub(super) fn send(&self, packet: &[u8]) {
        for p in self.state.peers.locked().iter() {
            let _ = p.to.try_send(packet.to_vec());
        }
    }
}

impl Drop for Wired {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Release);
        {
            let _one = self.state.bell.0.locked();
            self.state.bell.1.notify_all();
        }
        if let Some((here, thread)) = self.waits.take() {
            // A call of its own wakes it.
            while !thread.is_finished() {
                let _ = TcpStream::connect_timeout(&here, Duration::from_millis(50));
                std::thread::sleep(Duration::from_millis(1));
            }
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
        for p in self.state.peers.locked().drain(..) {
            let _ = p.stream.shutdown(Shutdown::Both);
        }
    }
}

impl State {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn calls(self: Arc<Self>, to: SocketAddr) {
        let mut wait = AGAIN[0];
        while !self.stopped() {
            if let Ok(stream) = TcpStream::connect_timeout(&to, RINGS) {
                wait = AGAIN[0];
                self.serves(stream, to);
            }
            let bell = self.bell.0.locked();
            if self.stopped() {
                return;
            }
            drop(self.bell.1.wait_timeout(bell, wait));
            wait = (wait * 2).min(AGAIN[1]);
        }
    }

    fn answers(self: Arc<Self>, listener: &TcpListener, others: bool) {
        loop {
            let call = listener.accept();
            if self.stopped() {
                return;
            }
            match call {
                Ok((stream, from)) if (others || from.ip().is_loopback()) && self.peers.locked().len() < CALLERS => {
                    let mine = self.clone();
                    let _ = std::thread::Builder::new().name("osc-route-tcp-in".into()).spawn(move || mine.serves(stream, from));
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    /// Reads until the other side is gone; a thread of its own writes.
    fn serves(self: &Arc<Self>, stream: TcpStream, from: SocketAddr) {
        let IpAddr::V4(from) = from.ip() else { return };
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(WRITES));
        // One that is gone without a word is noticed all the same.
        let _ = orbiters_core::osc::notices_the_end(&stream);
        let stream = Arc::new(stream);
        let (kept, writes) = (stream.clone(), stream.clone());
        let (to, waits) = sync_channel::<Vec<u8>>(WAITS);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        // How the other side speaks, once it did: 1 with lengths, 2 with marks.
        let heard = Arc::new(AtomicU64::new(0));
        let (state, says) = (self.clone(), heard.clone());
        let writer = std::thread::Builder::new().name("osc-route-tcp-out".into()).spawn(move || {
            while let Ok(packet) = waits.recv() {
                let slip = match says.load(Ordering::Relaxed) { 0 => state.slip.load(Ordering::Relaxed), n => n == 2 };
                if (&*writes).write_all(&packed(&packet, slip)).is_err() {
                    let _ = writes.shutdown(Shutdown::Both);
                    return;
                }
            }
        });
        if writer.is_err() {
            return;
        }
        self.peers.locked().push(Peer { id, to, stream: kept });
        let mut cutter = Cutter::default();
        let mut buf = vec![0u8; 16_384];
        while !self.stopped() {
            match (&*stream).read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let read = cutter.take(&buf[..n], |packet| (self.takes)(from, packet));
                    if let Some(slip) = cutter.slip() {
                        heard.store(1 + u64::from(slip), Ordering::Relaxed);
                    }
                    if read.is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
        self.peers.locked().retain(|p| p.id != id);
    }
}
