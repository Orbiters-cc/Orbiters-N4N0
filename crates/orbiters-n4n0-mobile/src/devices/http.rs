//! Orbiters over HTTPS for My devices on a phone: the `/n4n0/devices` routes with the member's credential
//! ([`orbiters_sync::remote::Transport`]), and the device's event stream (`GET /n4n0/devices/events`), read a line at a
//! time and given up when it stays silent (Orbiters sends a comment line every 20 s).

use super::{Connector, Identity, Link};
use orbiters_sync::keys::DeviceKey;
use orbiters_sync::remote::{Remote, Transport};
use orbiters_sync::server::Fail;
use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

/// The most an answer of Orbiters may hold (a mailbox page of 50 items of 16 KB is under it).
const ANSWER_MOST: u64 = 4 << 20;
const STREAM_IDLE: Duration = Duration::from_secs(70);
/// A line of the stream longer than this is not one of ours: the stream is opened again.
const LINE_MOST: u64 = 64 * 1024;

struct Https {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl Transport for Https {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)> {
        let mut request = ureq::http::Request::builder().method(method).uri(format!("{}{path}", self.base)).header("Authorization", format!("Bearer {}", self.token));
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        let mut response = self.agent.run(request.body(body.map(<[u8]>::to_vec).unwrap_or_default())?)?;
        let status = response.status().as_u16();
        let bytes = response.body_mut().with_config().limit(ANSWER_MOST).read_to_vec()?;
        Ok((status, bytes))
    }
}

fn agent(whole: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        // A credential of another environment is refused here, before anything is sent.
        .middleware(orbiters_core::origin::guard)
        .tls_config(orbiters_core::http_tls())
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(whole)
        .user_agent(format!("Orbiters-N4N0-mobile/{}", orbiters_core::app_version()))
        .build()
        .new_agent()
}

fn https(id: &Identity) -> Https {
    Https { base: format!("{}/n4n0/devices", id.api.trim_end_matches('/')), token: id.token.clone(), agent: agent(Some(Duration::from_secs(20))) }
}

impl Link for Remote<Https> {
    fn capable(&mut self) -> Result<bool, Fail> {
        Remote::capable(self)
    }
    fn session(&self) -> Option<String> {
        Remote::session(self).map(str::to_string)
    }
}

/// Orbiters itself.
pub struct Orbiters;

impl Connector for Orbiters {
    fn capable(&self, id: &Identity) -> Result<bool, Fail> {
        // The question names no device: the key here is never sent.
        Remote::new(https(id), DeviceKey::generate()).capable()
    }

    fn link(&self, id: &Identity, key: &DeviceKey, name: &str) -> Box<dyn Link> {
        Box::new(Remote::new(https(id), DeviceKey::from_bytes(&key.to_bytes())).named(name))
    }

    fn follow(&self, id: &Identity, session: &str, still: &dyn Fn() -> bool, each: &dyn Fn()) -> anyhow::Result<()> {
        let url = format!("{}/n4n0/devices/events", id.api.trim_end_matches('/'));
        let request = ureq::http::Request::builder()
            .method("GET")
            .uri(url)
            .header("Authorization", format!("Bearer {}", id.token))
            .header("Accept", "text/event-stream")
            .header("X-Orbiters-Device-Session", session)
            .header("X-Orbiters-Devices", "2.5")
            .body(())?;
        let response = agent(None).run(request)?;
        anyhow::ensure!(response.status().as_u16() == 200, "the stream answered {}", response.status().as_u16());
        let reader = Silent::new(response.into_body().into_reader(), STREAM_IDLE);
        let mut lines = BufReader::new(reader);
        let mut event = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            let n = (&mut lines).take(LINE_MOST).read_line(&mut line)?;
            if n == 0 || !still() {
                return Ok(());
            }
            anyhow::ensure!(line.ends_with('\n'), "a line too long");
            let text = line.trim_end_matches(['\r', '\n']);
            if text.is_empty() {
                // A whole event: only a hint to read again, whatever it carries.
                if orbiters_sync::remote::Event::parse(&event) == orbiters_sync::remote::Event::Changed {
                    each();
                }
                event.clear();
            } else if let Some(name) = text.strip_prefix("event:") {
                event = name.trim().to_string();
            }
        }
    }
}

/// A reader that ends (with an error) when nothing came for `idle`: a connection that died without a word is opened
/// again. The read itself runs on a thread of its own, since ureq's reads only have a timeout for the whole answer.
struct Silent {
    rx: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    idle: Duration,
    rest: Vec<u8>,
}

impl Silent {
    fn new(mut inner: impl Read + Send + 'static, idle: Duration) -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let _ = std::thread::Builder::new().name("devices-stream-read".into()).spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                let got = match inner.read(&mut buf) {
                    Ok(0) => Ok(Vec::new()),
                    Ok(n) => Ok(buf[..n].to_vec()),
                    Err(e) => Err(e),
                };
                let end = !matches!(&got, Ok(b) if !b.is_empty());
                // The follower went away (the app left, another account): the connection is dropped with this thread.
                if tx.send(got).is_err() || end {
                    return;
                }
            }
        });
        Self { rx, idle, rest: Vec::new() }
    }
}

impl Read for Silent {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.rest.is_empty() {
            match self.rx.recv_timeout(self.idle) {
                Ok(Ok(bytes)) => self.rest = bytes,
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the stream stayed silent")),
            }
        }
        let n = out.len().min(self.rest.len());
        out[..n].copy_from_slice(&self.rest[..n]);
        self.rest.drain(..n);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A stand-in for Orbiters' stream: one answer, written as given, then closed (or kept open and silent).
    fn stand_in(body: &'static str, keep_open: bool) -> (Identity, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let id = Identity { api: format!("http://{}", listener.local_addr().unwrap()), env: "development".into(), member: 7, token: "stand-in".into() };
        orbiters_core::origin::issued(&id.token, &id.api);
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 2048];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                request.extend_from_slice(&buf[..n]);
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
            stream.write_all(body.as_bytes()).unwrap();
            stream.flush().unwrap();
            if keep_open {
                std::thread::sleep(Duration::from_secs(3));
            }
            String::from_utf8_lossy(&request).to_string()
        });
        (id, handle)
    }

    #[test]
    fn the_stream_names_its_session_and_each_change_is_a_hint() {
        let (id, server) = stand_in(": ping\n\nevent: items_changed\ndata: {}\n\nevent: something_new\ndata: {}\n\nevent: pairing_changed\n\n", false);
        let hints = AtomicUsize::new(0);
        Orbiters.follow(&id, "session-1", &|| true, &|| {
            hints.fetch_add(1, Ordering::SeqCst);
        }).unwrap();
        assert_eq!(hints.load(Ordering::SeqCst), 2, "two changes; the ping and the unknown event are nothing");
        let request = server.join().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("get /n4n0/devices/events "), "{request}");
        assert!(request.contains("x-orbiters-device-session: session-1"));
        assert!(request.contains("x-orbiters-devices: 2.5"), "the server refuses a client that names no protocol");
        assert!(request.contains("authorization: bearer stand-in"));
    }

    #[test]
    fn a_silent_stream_is_given_up() {
        let (_tx, rx) = std::sync::mpsc::sync_channel::<std::io::Result<Vec<u8>>>(1);
        let mut silent = Silent { rx, idle: Duration::from_millis(50), rest: Vec::new() };
        let e = silent.read(&mut [0u8; 8]).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_credential_of_another_server_is_never_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let id = Identity { api: format!("http://{}", listener.local_addr().unwrap()), env: "development".into(), member: 7, token: "issued-by-another-server".into() };
        orbiters_core::origin::issued(&id.token, "http://127.0.0.1:1");
        listener.set_nonblocking(true).unwrap();
        assert!(Orbiters.capable(&id).is_err());
        assert!(listener.accept().is_err(), "nothing reached the server");
    }
}
