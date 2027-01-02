//! A problem report made once: what the person reads before Send and what goes are the same bytes ([`Sealed`]). The feedback page
//! shows [`Sealed::shown`] and sends that very [`Sealed`]; the headset's Report a problem sends one too ([`super::send::problem`]).

use super::mask::Masker;
use super::send::{problem_body, send_problem, Problem, System};
use super::{Kind, Severity, TrailLine, Waiting};

/// What a report is made from, held still from when the page opened: the app's last lines then, who is signed in, the masking.
pub struct Prepared {
    masker: Masker,
    session: String,
    role: String,
    trail: Vec<TrailLine>,
    at: (String, u64),
    env: String,
    account: Option<String>,
    system: System,
    id: String,
    /// The content sent with `id`: something else goes under another id, the same again (its answer was lost) under this one.
    tried: Option<String>,
}

/// One report, ready: its bytes.
#[derive(Clone)]
pub struct Sealed {
    body: Vec<u8>,
    content: String,
    env: String,
    account: Option<String>,
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

impl Prepared {
    /// Reads the account file for the masking: not on a thread that draws, where it can be helped.
    pub fn now() -> Self {
        let (session, role, trail) = super::here_now();
        let raw = super::raw(Severity::Warn, Kind::Log, String::new(), String::new(), String::new());
        let env = super::env_now();
        let account = super::account_now(&env);
        Self { masker: Masker::new(&super::identity()), session, role, trail, at: (raw.at, raw.at_ms), env, account, system: System::here(), id: new_id(), tried: None }
    }

    /// How many lines of the app's go with it.
    pub fn lines(&self) -> usize {
        self.trail.len().min(super::TRAIL_MAX)
    }

    /// The report with `message`, the app's last lines unless they are left out, and a picture (a PNG).
    pub fn seal(&mut self, message: &str, lines: bool, picture: Option<&[u8]>) -> Sealed {
        let content = super::send::digest(&serde_json::json!([message, lines, picture.map(super::send::digest_bytes)]).to_string());
        if self.tried.as_ref().is_some_and(|tried| *tried != content) {
            (self.id, self.tried) = (new_id(), None);
        }
        let mut raw = super::raw(Severity::Warn, Kind::Log, super::PROBLEM.to_string(), message.to_string(), self.role.clone());
        (raw.at, raw.at_ms) = self.at.clone();
        let mut report: Waiting = super::made(&self.masker, raw, &self.session, if lines { &self.trail } else { &[] });
        report.id = self.id.clone();
        Sealed::of(problem_body(&report, &self.system, picture), content, self.env.clone(), self.account.clone())
    }

    /// `sealed` is about to go: the same content again is the same report.
    pub fn sending(&mut self, sealed: &Sealed) {
        self.tried = Some(sealed.content.clone());
    }

    /// Orbiters has it: the next is another.
    pub fn sent(&mut self) {
        (self.id, self.tried) = (new_id(), None);
    }

    /// Made of these lines, for nobody and for `env` (the pictures' fixtures, tests).
    pub fn sample(env: &str, lines: &[(&str, &str)]) -> Self {
        let trail = lines.iter().map(|(at, text)| TrailLine { at: (*at).into(), level: Severity::Info, text: (*text).into(), offset_ms: None, at_ms: 0 }).collect();
        let system = System { os: "Windows 11 (10.0.26100)".into(), platform: "windows".into(), vr: None }; // i18n: not shown (a sample report)
        Self {
            masker: Masker::new(&Default::default()),
            session: "5f3a9c0144d04b7e8a1c2d3e4f506172".into(),
            role: "window".into(),
            trail,
            at: ("2026-12-24T14:30:00Z".into(), 0),
            env: env.into(),
            account: None,
            system,
            id: "0b9d5c1e000340008000000000000003".into(),
            tried: None,
        }
    }
}

impl Sealed {
    pub(super) fn of(body: serde_json::Value, content: String, env: String, account: Option<String>) -> Self {
        Self { body: serde_json::to_vec(&body).unwrap_or_default(), content, env, account }
    }

    /// The bytes that go to Orbiters.
    pub fn bytes(&self) -> &[u8] {
        &self.body
    }

    /// Every word of [`Sealed::bytes`], read back from them, a row each: what it is about, then the app's lines. The picture is
    /// not a text: the page shows it itself.
    pub fn shown(&self) -> Vec<String> {
        let Ok(serde_json::Value::Object(mut body)) = serde_json::from_slice(&self.body) else { return Vec::new() };
        body.remove("picture");
        let mut info = match body.remove("browserInfo") {
            Some(serde_json::Value::Object(info)) => info,
            _ => Default::default(),
        };
        let trail = info.remove("trail");
        let mut rows = Vec::new();
        let word = |v: &serde_json::Value| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
        // The words first, then every other field there is by its name: one added to reports later shows by itself.
        if let Some(message) = body.remove("message") {
            rows.push(word(&message));
        }
        for (name, value) in body.iter().chain(&info) {
            if !matches!(value, serde_json::Value::Null) && value.as_str() != Some("") {
                rows.push(format!("{name}: {}", word(value)));
            }
        }
        for line in trail.as_ref().and_then(|t| t.as_array()).into_iter().flatten() {
            let of = |key: &str| line.get(key).map(word).unwrap_or_default();
            rows.push(format!("{}  {}  {}", of("at"), of("level"), of("text")));
        }
        rows
    }

    /// Sends it now, with the account signed in when it is still the one it was made for. Blocking.
    pub fn send(&self) -> Problem {
        send_problem(&self.env, self.account.as_deref(), &self.body)
    }

    pub fn has_picture(&self) -> bool {
        serde_json::from_slice::<serde_json::Value>(&self.body).is_ok_and(|body| body.get("picture").is_some())
    }

    /// The report's own number: the same for the same content sent again.
    pub fn id(&self) -> String {
        serde_json::from_slice::<serde_json::Value>(&self.body).ok().and_then(|body| Some(body["deliveryId"].as_str()?.to_string())).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    const LINES: [(&str, &str); 3] = [("2026-12-24T14:29:01Z", "window: the page Home opened"), ("2026-12-24T14:29:40Z", "capture: \"camera\" closed\tat 3"), ("2026-12-24T14:29:59Z", "window: l'été, 星")];

    /// Takes one request and answers it; the request's body.
    fn orbiters(answer: &'static str) -> (String, std::thread::JoinHandle<Vec<u8>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut got, mut part) = (Vec::new(), [0; 4096]);
            loop {
                let n = stream.read(&mut part).unwrap();
                got.extend_from_slice(&part[..n]);
                let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let head = String::from_utf8_lossy(&got[..end]).to_lowercase();
                let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).unwrap().trim().parse().unwrap();
                assert!(head.contains("content-type: application/json"), "{head}");
                if got.len() >= end + 4 + length {
                    stream.write_all(format!("HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).unwrap();
                    return got[end + 4..].to_vec();
                }
            }
        });
        (base, server)
    }

    fn leaves(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => m.values().for_each(|v| leaves(v, out)),
            serde_json::Value::Array(a) => a.iter().for_each(|v| leaves(v, out)),
            serde_json::Value::String(s) => out.push(s.clone()),
            _ => {}
        }
    }

    /// What the page shows is what Orbiters gets: the very bytes, and no text in them that was not shown.
    #[test]
    fn what_was_shown_is_what_goes_byte_for_byte() {
        let (base, server) = orbiters(r#"{"success":true,"pictureKept":true}"#);
        let mut prepared = Prepared::sample(&base, &LINES);
        let sealed = prepared.seal("Problem report (desktop): a menu is wrong. It « stays »", true, Some(b"png"));
        let shown = sealed.shown();
        assert_eq!(sealed.send(), Problem::Taken { picture: true });
        let got = server.join().unwrap();
        assert_eq!(got, sealed.bytes());
        let mut body: serde_json::Value = serde_json::from_slice(&got).unwrap();
        assert_eq!(body.as_object_mut().unwrap().remove("picture").unwrap(), "cG5n");
        let mut texts = Vec::new();
        leaves(&body, &mut texts);
        assert!(texts.len() > 15, "{texts:?}");
        for text in texts {
            assert!(shown.iter().any(|row| row.contains(&text)), "goes and is not shown: {text:?}\n{shown:#?}");
        }
    }

    #[test]
    fn the_lines_left_out_do_not_go() {
        let mut prepared = Prepared::sample("http://127.0.0.1:1/", &LINES);
        let sealed = prepared.seal("x", false, None);
        let body = String::from_utf8(sealed.bytes().to_vec()).unwrap();
        assert!(LINES.iter().all(|(_, text)| !body.contains(&text[..12])), "{body}");
        assert!(!sealed.shown().iter().any(|row| row.contains("window: ")));
    }

    /// The same report again is one report to Orbiters; changed, it is another. Typing before any Send changes no id.
    #[test]
    fn sent_again_it_is_the_same_report_and_changed_another() {
        let id = Sealed::id;
        let mut prepared = Prepared::sample("http://127.0.0.1:1/", &LINES);
        let first = prepared.seal("a", true, None);
        let typed = prepared.seal("ab", true, None);
        assert_eq!(id(&first), id(&typed));
        prepared.sending(&typed);
        assert_eq!(prepared.seal("ab", true, None).bytes(), typed.bytes(), "the same, whenever it is made");
        let other = prepared.seal("ab", true, Some(b"png"));
        assert_ne!(id(&other), id(&typed));
        assert_eq!(id(&prepared.seal("ab!", true, None)), id(&other), "nothing went under it yet");
        prepared.sending(&other);
        prepared.sent();
        assert_ne!(id(&prepared.seal("ab", true, Some(b"png"))), id(&other));
        assert!(id(&other).len() == 32);
    }

    #[test]
    fn names_are_masked_in_what_is_shown_as_in_what_goes() {
        let mut prepared = Prepared::sample("http://127.0.0.1:1/", &[("2026-12-24T14:29:01Z", "friend Marguerite came online")]);
        prepared.masker = Masker::new(&super::super::Identity { names: vec!["Marguerite".into()], ..Default::default() });
        let sealed = prepared.seal("Marguerite can't hear me", true, None);
        assert!(!String::from_utf8_lossy(sealed.bytes()).contains("Marguerite"));
        assert!(!sealed.shown().join("\n").contains("Marguerite"));
    }
}
