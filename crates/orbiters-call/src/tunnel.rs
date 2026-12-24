//! The relay over TCP and TLS, for networks that let no UDP out. WebRTC here (webrtc-rs 0.21) allocates relays over UDP
//! only, so this program stands in between: a socket on this computer that WebRTC takes for one more relay, and behind it
//! one TCP or TLS connection to the real one, carrying the same messages framed as RFC 8656 §12.5 wants them on a stream.
//! Nothing in the messages names the transport, and nothing is read or changed on the way: the relay's credentials and the
//! call's encryption stay between WebRTC and the relay, and between the two people.
//!
//! It holds back until UDP had its chance ([`HOLD`]), and opens nothing when a relay answered over UDP. Then it tries its
//! routes a moment apart and keeps the first that answers, so a network that takes a connection but lets nothing through
//! costs nothing more than that moment, and no relay is allocated twice.

use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::Notify;
use tokio::task::{JoinHandle, JoinSet};
use tokio_rustls::rustls;

/// How long the relay over UDP has before this one is tried: it answers within 100 ms on most networks.
const HOLD: Duration = Duration::from_millis(700);
/// Each route starts this long after the one before it.
const STAGGER: Duration = Duration::from_millis(250);
/// A route that has not answered by then never will.
const ROUTE_TIMEOUT: Duration = Duration::from_secs(8);
/// Sound that waited longer than this for a slow connection is left out: late, it would only push the call behind.
const STALE: Duration = Duration::from_millis(400);
/// The largest message carried (sound packets and relay requests are far smaller).
const MOST: usize = 4096;
/// What waits to be sent at most.
const QUEUE_MOST: usize = 256;

/// One way to the relay that is not UDP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

impl Route {
    /// What the log calls it: never the address.
    pub fn name(&self) -> String {
        format!("{} {}", if self.tls { "TLS" } else { "TCP" }, self.port)
    }
}

/// Whether a relay answered over UDP (set by the call).
pub type Answered = Arc<AtomicBool>;

pub struct Tunnel {
    /// Where WebRTC finds it.
    pub addr: SocketAddr,
    routes: Vec<Route>,
    /// The route in use, one more than its place in `routes` (0: none yet).
    used: Arc<AtomicU8>,
    task: JoinHandle<()>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Tunnel {
    /// On `ip`, the address the call's own socket is bound to: only this computer talks to it.
    pub async fn start(ip: IpAddr, routes: Vec<Route>, answered: Answered) -> std::io::Result<Self> {
        let near = Arc::new(UdpSocket::bind(SocketAddr::new(ip, 0)).await?);
        let addr = near.local_addr()?;
        let used = Arc::new(AtomicU8::new(0));
        let task = tokio::spawn(run(near, routes.clone(), answered, used.clone()));
        Ok(Self { addr, routes, used, task })
    }

    /// The route the relay was reached by, once one answered.
    pub fn route(&self) -> Option<&Route> {
        (self.used.load(Ordering::Relaxed) as usize).checked_sub(1).and_then(|i| self.routes.get(i))
    }
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

async fn run(near: Arc<UdpSocket>, routes: Vec<Route>, answered: Answered, used: Arc<AtomicU8>) {
    let ip = near.local_addr().map(|a| a.ip());
    let mut buffer = [0u8; MOST];
    let started = Instant::now();
    // WebRTC's first request, and where it asks from. It asks again until it is answered, so those held back are not lost.
    let (first, webrtc) = loop {
        let Ok((n, from)) = near.recv_from(&mut buffer).await else { return };
        // Only from this computer.
        if ip.as_ref().is_ok_and(|ip| *ip == from.ip()) && framed(&buffer[..n]).is_some() {
            if answered.load(Ordering::Relaxed) {
                continue;
            }
            tokio::time::sleep(HOLD.saturating_sub(started.elapsed())).await;
            if !answered.load(Ordering::Relaxed) {
                break (buffer[..n].to_vec(), from);
            }
        }
    };
    let mut tries = JoinSet::new();
    for (i, route) in routes.iter().cloned().enumerate() {
        let first = first.clone();
        tries.spawn(async move {
            tokio::time::sleep(STAGGER * i as u32).await;
            let name = route.name();
            let result = match tokio::time::timeout(ROUTE_TIMEOUT, ask(route, &first)).await {
                Ok(result) => result,
                Err(_) => Err(std::io::ErrorKind::TimedOut.into()),
            };
            if let Err(e) = &result {
                eprintln!("call: the relay over {name}: {}", e.kind());
            }
            result.map(|(stream, answer)| (i, stream, answer))
        });
    }
    let (i, stream, answer) = loop {
        match tries.join_next().await {
            Some(Ok(Ok(won))) => break won,
            Some(_) => {}
            None => return,
        }
    };
    // The others end here, before they asked for anything the relay would keep.
    drop(tries);
    used.store(i as u8 + 1, Ordering::Relaxed);
    let _ = near.send_to(&answer, webrtc).await;
    carry(near, webrtc, stream).await;
}

/// Connects by `route`, asks `first` and waits for its answer.
async fn ask(route: Route, first: &[u8]) -> std::io::Result<(Box<dyn Stream>, Vec<u8>)> {
    let tcp = TcpStream::connect((route.host.as_str(), route.port)).await?;
    tcp.set_nodelay(true)?;
    let mut stream: Box<dyn Stream> = if route.tls {
        let name = rustls::pki_types::ServerName::try_from(route.host).map_err(std::io::Error::other)?;
        Box::new(tokio_rustls::TlsConnector::from(tls()?).connect(name, tcp).await?)
    } else {
        Box::new(tcp)
    };
    stream.write_all(&padded(first)).await?;
    stream.flush().await?;
    let answer = read_message(&mut stream).await?;
    Ok((stream, answer))
}

/// The certificate is checked against Mozilla's roots; ring by name, as the call's own encryption.
fn tls() -> std::io::Result<Arc<rustls::ClientConfig>> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(std::io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// Both ways until the connection ends. The call then hears nothing more and ends by its own rules.
async fn carry(near: Arc<UdpSocket>, webrtc: SocketAddr, stream: Box<dyn Stream>) {
    let (mut from_relay, mut to_relay) = tokio::io::split(stream);
    let waiting = Arc::new((Mutex::new(VecDeque::<(Instant, Vec<u8>)>::new()), Notify::new()));
    let collect = async {
        let mut buffer = [0u8; MOST];
        while let Ok((n, from)) = near.recv_from(&mut buffer).await {
            if from == webrtc && framed(&buffer[..n]).is_some() {
                let mut queue = waiting.0.lock().unwrap();
                if queue.len() < QUEUE_MOST {
                    queue.push_back((Instant::now(), padded(&buffer[..n])));
                }
                drop(queue);
                waiting.1.notify_one();
            }
        }
    };
    let send = async {
        loop {
            let next = waiting.0.lock().unwrap().pop_front();
            match next {
                Some((since, message)) => {
                    if is_channel(&message) && since.elapsed() > STALE {
                        continue;
                    }
                    if to_relay.write_all(&message).await.is_err() || to_relay.flush().await.is_err() {
                        break;
                    }
                }
                None => waiting.1.notified().await,
            }
        }
    };
    let receive = async {
        while let Ok(message) = read_message(&mut from_relay).await {
            let _ = near.send_to(&message, webrtc).await;
        }
    };
    tokio::select! {
        _ = collect => {}
        _ = send => {}
        _ = receive => {}
    }
    eprintln!("call: the connection to the relay ended");
}

/// Sound and the rest of the call (channel data), rather than a request to the relay.
fn is_channel(message: &[u8]) -> bool {
    message.first().is_some_and(|b| b & 0xC0 == 0x40)
}

/// How long the message that `head` (4 bytes at least) begins is, and how long it is on a stream: a request (STUN) says its
/// length without its 20 bytes of header, channel data without its 4, and is filled up to a multiple of 4.
fn lengths(head: &[u8]) -> Option<(usize, usize)> {
    let body = u16::from_be_bytes([*head.get(2)?, *head.get(3)?]) as usize;
    let length = match head[0] & 0xC0 {
        0x00 => 20 + body,
        0x40 => 4 + body,
        _ => return None,
    };
    let on_stream = length.next_multiple_of(4);
    (on_stream <= MOST).then_some((length, on_stream))
}

/// `message` when it is one whole relay message.
fn framed(message: &[u8]) -> Option<&[u8]> {
    lengths(message).filter(|(length, on_stream)| message.len() == *length || message.len() == *on_stream).map(|_| message)
}

fn padded(message: &[u8]) -> Vec<u8> {
    let mut out = message.to_vec();
    out.resize(message.len().next_multiple_of(4), 0);
    out
}

async fn read_message(stream: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut message = vec![0; 4];
    stream.read_exact(&mut message).await?;
    let (length, on_stream) = lengths(&message).ok_or(std::io::ErrorKind::InvalidData)?;
    message.resize(on_stream, 0);
    stream.read_exact(&mut message[4..]).await?;
    message.truncate(length);
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    use tokio::net::TcpListener;

    const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn request() -> Vec<u8> {
        let mut m = vec![0, 3, 0, 8];
        m.extend([7; 16 + 8]);
        m
    }

    /// 5 bytes of sound on channel 0x4001: 9 bytes as a datagram, 12 on a stream.
    fn sound() -> Vec<u8> {
        vec![0x40, 1, 0, 5, 1, 2, 3, 4, 5]
    }

    fn route(listener: &TcpListener) -> Route {
        Route { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port(), tls: false }
    }

    async fn receive(socket: &UdpSocket) -> Vec<u8> {
        let mut buffer = [0; 256];
        let n = tokio::time::timeout(Duration::from_secs(5), socket.recv(&mut buffer)).await.expect("an answer").unwrap();
        buffer[..n].to_vec()
    }

    #[tokio::test]
    async fn messages_cross_both_ways_whole() {
        let relay = TcpListener::bind((HERE, 0)).await.unwrap();
        let tunnel = Tunnel::start(HERE, vec![route(&relay)], Answered::default()).await.unwrap();
        let webrtc = UdpSocket::bind((HERE, 0)).await.unwrap();
        webrtc.connect(tunnel.addr).await.unwrap();
        webrtc.send(&request()).await.unwrap();
        let (mut stream, _) = relay.accept().await.unwrap();
        assert_eq!(read_message(&mut stream).await.unwrap(), request());
        // Two answers that arrive as one piece, then one in two pieces, come out one by one, without their filling.
        let both = [padded(&request()), padded(&sound())].concat();
        stream.write_all(&both).await.unwrap();
        assert_eq!(receive(&webrtc).await, request());
        assert_eq!(receive(&webrtc).await, sound());
        stream.write_all(&padded(&sound())[..6]).await.unwrap();
        stream.flush().await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        stream.write_all(&padded(&sound())[6..]).await.unwrap();
        assert_eq!(receive(&webrtc).await, sound());
        // Sound goes out filled up to 4 bytes.
        webrtc.send(&sound()).await.unwrap();
        let mut got = [0; 12];
        stream.read_exact(&mut got).await.unwrap();
        assert_eq!(got.to_vec(), padded(&sound()));
        assert_eq!(tunnel.route().map(|r| r.tls), Some(false));
    }

    #[tokio::test]
    async fn nothing_is_opened_when_udp_answered() {
        let relay = TcpListener::bind((HERE, 0)).await.unwrap();
        let answered = Answered::default();
        let tunnel = Tunnel::start(HERE, vec![route(&relay)], answered.clone()).await.unwrap();
        let webrtc = UdpSocket::bind((HERE, 0)).await.unwrap();
        webrtc.connect(tunnel.addr).await.unwrap();
        webrtc.send(&request()).await.unwrap();
        answered.store(true, Ordering::Relaxed);
        assert!(tokio::time::timeout(HOLD * 2, relay.accept()).await.is_err());
        assert!(tunnel.route().is_none());
    }

    /// A network that takes the connection and lets nothing through does not hold up the next route.
    #[tokio::test]
    async fn a_route_that_never_answers_gives_way() {
        let (silent, relay) = (TcpListener::bind((HERE, 0)).await.unwrap(), TcpListener::bind((HERE, 0)).await.unwrap());
        let tunnel = Tunnel::start(HERE, vec![route(&silent), route(&relay)], Answered::default()).await.unwrap();
        let webrtc = UdpSocket::bind((HERE, 0)).await.unwrap();
        webrtc.connect(tunnel.addr).await.unwrap();
        webrtc.send(&request()).await.unwrap();
        let (mut stream, _) = relay.accept().await.unwrap();
        read_message(&mut stream).await.unwrap();
        stream.write_all(&request()).await.unwrap();
        assert_eq!(receive(&webrtc).await, request());
        assert_eq!(tunnel.route(), Some(&route(&relay)));
    }

    #[test]
    fn what_is_no_relay_message_is_left_out() {
        assert!(framed(&request()).is_some());
        assert!(framed(&sound()).is_some());
        assert!(framed(&sound()[..7]).is_none(), "cut short");
        assert!(framed(&[0x80, 0, 0, 0]).is_none());
        assert!(framed(&[0]).is_none());
        assert!(lengths(&[0x40, 0, 0xFF, 0xFF]).is_none(), "longer than anything a call sends");
    }
}
