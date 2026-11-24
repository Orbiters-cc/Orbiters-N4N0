//! The moment a request that changes something is handed to the network: right before the first byte of its body goes, after
//! whatever was prepared, waited for or connected. What may have been taken back meanwhile is asked there, and a request that is
//! refused sends nothing of itself.

use std::io::{self, Read};
use std::sync::{Arc, Mutex};
use ureq::http::{header, HeaderValue, Method, Request, Response};
use ureq::middleware::{Middleware, MiddlewareNext};
use ureq::{Body, SendBody};

type Ask = dyn Fn() -> anyhow::Result<()> + Send + Sync;

/// What is asked at that moment, for one request.
#[derive(Clone)]
pub struct Handoff {
    ask: Arc<Ask>,
    refused: Arc<Mutex<Option<anyhow::Error>>>,
    /// A test's: called at the wire, before it is asked there.
    wire: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Handoff {
    pub fn new(ask: impl Fn() -> anyhow::Result<()> + Send + Sync + 'static) -> Self {
        Self { ask: Arc::new(ask), refused: Arc::default(), wire: None }
    }

    /// With something done at the wire, right before it is asked there (a test's, of what is taken back that late).
    pub fn with_wire(mut self, wire: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        self.wire = wire;
        self
    }

    /// The request is about to go: everything before it is done.
    pub fn at_wire(&self) {
        if let Some(wire) = &self.wire {
            wire();
        }
    }

    /// Asked now: refused, nothing is to be sent.
    pub fn now(&self) -> io::Result<()> {
        (self.ask)().map_err(|why| {
            *self.refused.lock().unwrap() = Some(why);
            io::Error::other("called off") // i18n: not shown (said as why it was refused)
        })
    }

    /// Whether it was refused.
    pub fn refused(&self) -> bool {
        self.refused.lock().unwrap().is_some()
    }

    /// Why it was, taken.
    pub fn why(&self) -> Option<anyhow::Error> {
        self.refused.lock().unwrap().take()
    }

    /// `inner` as a request's body, asked as its first byte is.
    pub fn body<R: Read>(&self, inner: R) -> Gated<R> {
        Gated { inner, handoff: Some(self.clone()) }
    }
}

/// [`Handoff::body`].
pub struct Gated<R> {
    inner: R,
    handoff: Option<Handoff>,
}

impl<R: Read> Read for Gated<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(handoff) = self.handoff.take() {
            handoff.at_wire();
            handoff.now()?;
        }
        self.inner.read(buf)
    }
}

/// On every request of an agent that is not only a reading.
impl Middleware for Handoff {
    fn handle(&self, request: Request<SendBody>, next: MiddlewareNext) -> Result<Response<Body>, ureq::Error> {
        if matches!(*request.method(), Method::GET | Method::HEAD) {
            return next.handle(request);
        }
        let (mut parts, body) = request.into_parts();
        let mut reader = body.into_reader();
        if parts.headers.contains_key(header::CONTENT_LENGTH) {
            let mut gated = self.body(&mut reader);
            return next.handle(Request::from_parts(parts, SendBody::from_reader(&mut gated)));
        }
        // A small body made whole (JSON): its length is said, so that one called off is not one that ended.
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        if bytes.is_empty() {
            self.at_wire();
            self.now()?;
            return next.handle(Request::from_parts(parts, SendBody::none()));
        }
        parts.headers.insert(header::CONTENT_LENGTH, HeaderValue::from(bytes.len()));
        parts.headers.entry(header::CONTENT_TYPE).or_insert(HeaderValue::from_static("application/json"));
        let mut gated = self.body(io::Cursor::new(bytes));
        next.handle(Request::from_parts(parts, SendBody::from_reader(&mut gated)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Api;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// A server that keeps each request's line and the bytes of its body that came.
    fn server() -> (Api, Arc<Mutex<Vec<(String, usize)>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::at(&format!("http://{}/", listener.local_addr().unwrap()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut line, mut length) = (String::new(), 0usize);
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                loop {
                    let mut head = String::new();
                    if reader.read_line(&mut head).is_err() || head.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = head.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut got = 0;
                let mut byte = [0u8; 1];
                while got < length && matches!(reader.read(&mut byte), Ok(1)) {
                    got += 1;
                }
                log.lock().unwrap().push((line.trim().to_string(), got));
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
            }
        });
        (api, seen)
    }

    /// Asked once for each request, as its first byte is to go; refused, no byte of its body goes, and why is said.
    #[test]
    fn a_request_is_asked_about_as_its_first_byte_goes() {
        let (api, seen) = server();
        let (may, asked) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
        let handoff = || {
            let (may, asked) = (may.clone(), asked.clone());
            Handoff::new(move || {
                asked.fetch_add(1, Ordering::SeqCst);
                anyhow::ensure!(may.load(Ordering::SeqCst), "no");
                Ok(())
            })
        };
        let body = serde_json::json!({ "a": "b" });
        for (n, refused) in [(1, false), (2, true)] {
            may.store(!refused, Ordering::SeqCst);
            for send in ["put", "post", "delete", "big", "empty"] {
                let h = handoff();
                let gated = api.handing(h.clone());
                let url = gated.url("x");
                let before = (asked.load(Ordering::SeqCst), seen.lock().unwrap().iter().map(|(_, got)| got).sum::<usize>());
                let sent = match send {
                    "put" => gated.agent().put(&url).send_json(&body).is_ok(),
                    "post" => gated.agent().post(&url).send_json(&body).is_ok(),
                    "delete" => gated.agent().delete(&url).force_send_body().send_json(&body).is_ok(),
                    "big" => gated.agent().post(&url).header("Content-Length", "100000").send(SendBody::from_owned_reader(io::Cursor::new(vec![7u8; 100_000]))).is_ok(),
                    _ => gated.agent().delete(&url).call().is_ok(),
                };
                assert_eq!((sent, h.refused()), (!refused, refused), "{send} {n}");
                assert_eq!(asked.load(Ordering::SeqCst), before.0 + 1, "{send} {n}: once");
                assert_eq!(h.why().map(|e| e.to_string()), refused.then(|| "no".to_string()));
                if refused {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    assert_eq!(seen.lock().unwrap().iter().map(|(_, got)| got).sum::<usize>(), before.1, "{send}: nothing of it");
                }
            }
        }
        let whole: Vec<usize> = seen.lock().unwrap().iter().take(5).map(|(_, got)| *got).collect();
        // (JSON, as it was written.)
        assert!(whole[..3].iter().all(|n| *n >= 9) && whole[3..] == [100_000, 0], "sent whole when allowed: {whole:?}");
        // A reading is asked nothing.
        let before = asked.load(Ordering::SeqCst);
        let gated = api.handing(handoff());
        assert!(gated.agent().get(&gated.url("x")).call().is_ok());
        assert_eq!(asked.load(Ordering::SeqCst), before);
    }
}
