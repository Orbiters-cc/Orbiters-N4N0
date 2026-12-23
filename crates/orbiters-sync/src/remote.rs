//! The server's `/n4n0/devices` v2 routes over any [`Transport`] (the desktop's HTTPS, a phone's): the [`Server`] trait, as one
//! device signed in with its key. The transport adds the member's credential; this adds the device session and signs in again
//! once when the server says the session ended.

use crate::enc::Hash;
use crate::ids::{b64u, DeviceId};
use crate::keys::{DeviceKey, Sig};
use crate::log::Entry;
use crate::pairing::Session;
use crate::server::{Fail, GrantOp, LogView, Page, Put, Server, Step};
use crate::wire::{Envelope, Item};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

/// One HTTP exchange with `/n4n0/devices` (paths relative to it). The member's credential is the transport's to add.
pub trait Transport: Send + Sync {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)>;
}

pub struct Remote<T: Transport> {
    transport: T,
    key: DeviceKey,
    session: Option<String>,
    member: Option<u64>,
    /// This device's name, as the emailed code and a waiting start over name it.
    name: String,
}

impl<T: Transport> Remote<T> {
    pub fn new(transport: T, key: DeviceKey) -> Self {
        Self { transport, key, session: None, member: None, name: String::new() }
    }

    /// This device's name for the emails and a start over (claimed, never trusted).
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.chars().take(64).collect();
        self
    }

    pub fn id(&self) -> DeviceId {
        self.key.id()
    }

    /// The member the credential is (known once signed in).
    pub fn member(&self) -> Option<u64> {
        self.member
    }

    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    fn raw(&self, method: &str, path: &str, body: Option<&Value>, session: bool) -> Result<Value, Fail> {
        let bytes = body.map(|b| serde_json::to_vec(b).unwrap_or_default());
        let mut headers = vec![("Content-Type", "application/json"), ("X-Orbiters-Devices", "2.5")];
        let s;
        if session {
            s = self.session.clone().unwrap_or_default();
            headers.push(("X-Orbiters-Device-Session", &s));
        }
        let (status, answer) = self.transport.call(method, path, &headers, bytes.as_deref()).map_err(|_| Fail::Unreachable)?;
        let v: Value = serde_json::from_slice(if answer.is_empty() { b"null" } else { &answer }).unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(v);
        }
        let code = v["code"].as_str().unwrap_or("unavailable").to_string();
        if status == 409 && code == "conflict" {
            return Err(Fail::Conflict(serde_json::from_value(v["item"].clone()).ok().map(Box::new)));
        }
        if status == 0 || status >= 500 {
            return Err(Fail::Unreachable);
        }
        Err(Fail::Refused(code))
    }

    /// Proves the device key (challenge, signature) and opens a session.
    pub fn sign_in(&mut self) -> Result<(), Fail> {
        let c = self.raw("POST", "/challenge", Some(&json!({ "device_id": self.id() })), false)?;
        let nonce = c["nonce"].as_str().ok_or(Fail::Unreachable)?.to_string();
        let member = c["member_id"].as_u64().ok_or(Fail::Unreachable)?;
        let sig = self.key.sign_session(member, &nonce);
        let s = self.raw("POST", "/session", Some(&json!({ "device_id": self.id(), "nonce": nonce, "signature": sig })), false)?;
        self.session = s["session"].as_str().map(str::to_string);
        self.member = Some(member);
        Ok(())
    }

    /// Whether the server offers devices to this member (its gate: DESIGN-V2 §1).
    pub fn capable(&self) -> Result<bool, Fail> {
        match self.raw("GET", "/capability", None, false) {
            // A success that does not say yes or no is not a no (VERIFY4 B5): not known, asked again.
            Ok(v) => v["enabled"].as_bool().ok_or(Fail::Unreachable),
            Err(Fail::Refused(c)) if c == "not_found" || c == "gate" => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn call<R: DeserializeOwned>(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<R, Fail> {
        if self.session.is_none() {
            self.sign_in()?;
        }
        let v = match self.raw(method, path, body.as_ref(), true) {
            Err(Fail::Refused(c)) if c == "device_session" => {
                self.sign_in()?;
                self.raw(method, path, body.as_ref(), true)?
            }
            other => other?,
        };
        serde_json::from_value(v).map_err(|_| Fail::Unreachable)
    }
}

/// A mutation's answer must say it was done (S09): anything else is as if nothing answered.
fn ok(v: Value) -> Result<(), Fail> {
    if v["ok"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err(Fail::Unreachable)
    }
}

fn step_name(step: &Step) -> (&'static str, Value) {
    match step {
        Step::Commit(h) => ("commit", json!(b64u(h))),
        Step::Nonce(n) => ("nonce", json!(b64u(n))),
        Step::Reveal(r) => ("reveal", json!(b64u(r))),
        Step::Confirm(s) => ("confirm", json!(b64u(s))),
        Step::Cancel => ("cancel", Value::Null),
    }
}

impl<T: Transport> Server for Remote<T> {
    fn log(&mut self, after: Option<u64>, mark: u64) -> Result<LogView, Fail> {
        let q = after.map_or(format!("?mark={mark}"), |a| format!("?after={a}&mark={mark}"));
        self.call("GET", &format!("/log{q}"), None)
    }

    fn append(&mut self, entries: &[Entry], envelopes: &[Envelope], pairing: Option<&[u8; 16]>) -> Result<(), Fail> {
        self.call::<Value>("POST", "/log", Some(json!({ "entries": entries, "envelopes": envelopes, "pairing": pairing.map(|p| b64u(p)) }))).and_then(ok)
    }

    fn genesis(&mut self, entry: &Entry, envelope: &Envelope, op: GrantOp, code: &str) -> Result<(), Fail> {
        let name = (!self.name.is_empty()).then(|| self.name.clone());
        self.call::<Value>("POST", "/genesis", Some(json!({ "entry": entry, "envelope": envelope, "op": op, "code": code, "name": name }))).and_then(ok)
    }

    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail> {
        let mut body = json!({ "op": op });
        if !self.name.is_empty() {
            body["name"] = json!(self.name);
        }
        self.call::<Value>("POST", "/codes", Some(body)).and_then(ok)
    }

    fn answer_reset(&mut self, accept: bool, genesis: &Hash, sig: &Sig) -> Result<(), Fail> {
        self.call::<Value>("POST", "/reset/answer", Some(json!({ "accept": accept, "genesis": b64u(genesis), "sig": b64u(sig) }))).and_then(ok)
    }

    fn envelopes(&mut self) -> Result<Vec<Envelope>, Fail> {
        let v: Value = self.call("GET", "/envelopes", None)?;
        serde_json::from_value(v["envelopes"].clone()).map_err(|_| Fail::Unreachable)
    }

    fn items(&mut self, after: u64) -> Result<Page, Fail> {
        self.call("GET", &format!("/items?after={after}"), None)
    }

    /// A typed receipt or nothing (S09): an answer that is not one keeps the operation queued.
    fn put(&mut self, expected: u64, item: &Item, op: &str, seq: u64) -> Result<Put, Fail> {
        self.call::<Put>("PUT", "/items", Some(json!({ "expected": expected, "item": item, "op": op, "seq": seq })))
    }

    fn pairing_open(&mut self, name: &str, platform: &str) -> Result<Session, Fail> {
        self.call("POST", "/pairings", Some(json!({ "name": name, "platform": platform })))
    }

    fn pairings(&mut self) -> Result<Vec<Session>, Fail> {
        let v: Value = self.call("GET", "/pairings", None)?;
        serde_json::from_value(v["pairings"].clone()).map_err(|_| Fail::Unreachable)
    }

    fn pairing_step(&mut self, session: &[u8; 16], step: Step) -> Result<(), Fail> {
        let (name, value) = step_name(&step);
        self.call::<Value>("POST", &format!("/pairings/{}/{name}", b64u(session)), Some(json!({ "value": value }))).and_then(ok)
    }
}

/// An event of the device's stream (`GET /n4n0/devices/events`): only a hint to sync; unknown names are ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Changed,
    Other,
}

impl Event {
    pub fn parse(name: &str) -> Self {
        match name {
            "log_changed" | "items_changed" | "pairing_changed" | "reset_pending" => Event::Changed,
            _ => Event::Other,
        }
    }
}
