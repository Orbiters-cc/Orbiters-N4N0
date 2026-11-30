//! The server's `/n4n0/devices` routes (`contracts/Docs/n4n0-devices.md`), over any [`Transport`]: the desktop's HTTPS client,
//! a phone's, or [`crate::fake`] in tests. The transport adds the member's credential; the client adds the device session and
//! signs in again once when the server says the session ended.

use crate::ids::DeviceId;
use crate::keys::DeviceKey;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Mutex;

/// One HTTP exchange with the server's `/n4n0/devices` (paths are relative to it: "" for the list, "/mailbox", …). The member's
/// credential is the transport's to add.
pub trait Transport: Send + Sync {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)>;
}

/// A failure the server answered.
#[derive(Clone, Debug, PartialEq)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
    /// What is stored, with a `version_conflict`.
    pub item: Option<Item>,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for ApiError {}

/// The code of a server answer behind `error`, if it is one.
pub fn code_of(error: &anyhow::Error) -> Option<&str> {
    error.downcast_ref::<ApiError>().map(|e| e.code.as_str())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub device_id: DeviceId,
    pub name: String,
    pub platform: String,
    #[serde(default)]
    pub app_version: Option<String>,
    pub state: String,
    #[serde(default)]
    pub approved_by: Option<DeviceId>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    #[serde(default)]
    pub this: bool,
    /// Made pending by another device's "Start over": which one, and when.
    #[serde(default)]
    pub reset_by: Option<DeviceId>,
    #[serde(default)]
    pub reset_at: Option<String>,
}

impl Device {
    pub fn approved(&self) -> bool {
        self.state == "approved"
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Registered {
    pub device: Device,
    pub session: String,
    pub member_id: u64,
    #[serde(default)]
    pub first: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Devices {
    pub devices: Vec<Device>,
    pub epoch: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub kind: String,
    pub id: String,
    pub version: u32,
    pub epoch: u32,
    #[serde(default)]
    pub ciphertext: Option<String>,
    pub seq: u64,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Page {
    pub items: Vec<Item>,
    pub cursor: u64,
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub from: DeviceId,
    pub epoch: u32,
    pub ciphertext: String,
    #[serde(default)]
    pub sent_at: Option<String>,
}

/// A ring sealed to one device, and the sealer's signature over it ([`crate::keys::DeviceKey::sign_envelope`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub sealed_key: String,
    pub signature: String,
}

/// The ring the server keeps sealed for this device (`GET /n4n0/devices/key`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Sealed {
    pub epoch: u32,
    pub sealed_key: String,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub sealer: Option<DeviceId>,
}

/// A comparison of codes as the server relays it (`GET /n4n0/devices/pairing`), values base64url.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    pub device: DeviceId,
    pub approver: DeviceId,
    pub commit: String,
    #[serde(default)]
    pub nonce: Option<String>,
    #[serde(default)]
    pub reveal: Option<String>,
}

/// What this device registers as.
#[derive(Clone, Debug)]
pub struct Identity {
    pub name: String,
    pub platform: String,
    pub app_version: String,
}

/// The device's side of the API: its key proves who it is, its session rides every call.
pub struct Client<T: Transport> {
    transport: T,
    key: DeviceKey,
    identity: Mutex<Identity>,
    session: Mutex<Option<(String, u64)>>,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T, key: DeviceKey, identity: Identity) -> Self {
        Self { transport, key, identity: Mutex::new(identity), session: Mutex::new(None) }
    }

    pub fn id(&self) -> DeviceId {
        self.key.id()
    }

    pub fn key(&self) -> &DeviceKey {
        &self.key
    }

    /// The member the session is for, once signed in.
    pub fn member_id(&self) -> Option<u64> {
        self.session.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|(_, m)| *m)
    }

    pub fn set_name(&self, name: &str) {
        self.identity.lock().unwrap_or_else(|p| p.into_inner()).name = name.to_string();
    }

    fn raw<R: DeserializeOwned>(&self, method: &str, path: &str, body: Option<Value>, session: Option<&str>) -> anyhow::Result<R> {
        let bytes = body.map(|b| serde_json::to_vec(&b)).transpose()?;
        let mut headers = vec![("Content-Type", "application/json")];
        if let Some(s) = session {
            headers.push(("X-Orbiters-Device-Session", s));
        }
        let (status, answer) = self.transport.call(method, path, &headers, bytes.as_deref())?;
        if (200..300).contains(&status) {
            return Ok(serde_json::from_slice(if answer.is_empty() { b"null" } else { &answer })?);
        }
        let v: Value = serde_json::from_slice(&answer).unwrap_or(Value::Null);
        Err(ApiError {
            status,
            code: v["code"].as_str().unwrap_or("unavailable").to_string(),
            message: v["message"].as_str().unwrap_or("").to_string(),
            item: v.get("item").and_then(|i| serde_json::from_value(i.clone()).ok()),
        }
        .into())
    }

    /// A challenge signed: (nonce, signature, the member the server says the credential is).
    fn proof(&self) -> anyhow::Result<(String, String, u64)> {
        let challenge: Value = self.raw("POST", "/challenge", Some(json!({ "device_id": self.id() })), None)?;
        let nonce = challenge["nonce"].as_str().ok_or_else(|| anyhow::anyhow!("no nonce"))?.to_string();
        let member = challenge["member_id"].as_u64().ok_or_else(|| anyhow::anyhow!("no member"))?;
        Ok((nonce.clone(), self.key.sign_session(member, &nonce), member))
    }

    /// Registers this device (or finds it registered) and signs in, as the member the transport's credential is.
    pub fn register(&self) -> anyhow::Result<Registered> {
        let (nonce, signature, _) = self.proof()?;
        let identity = self.identity.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let body = json!({ "device_id": self.id(), "name": identity.name, "platform": identity.platform, "app_version": identity.app_version, "nonce": nonce, "signature": signature });
        let registered: Registered = self.raw("POST", "", Some(body), None)?;
        *self.session.lock().unwrap_or_else(|p| p.into_inner()) = Some((registered.session.clone(), registered.member_id));
        Ok(registered)
    }

    /// A new session for a registered device.
    pub fn sign_in(&self) -> anyhow::Result<Device> {
        let (nonce, signature, member_id) = self.proof()?;
        let answer: Value = self.raw("POST", "/session", Some(json!({ "device_id": self.id(), "nonce": nonce, "signature": signature })), None)?;
        let session = answer["session"].as_str().ok_or_else(|| anyhow::anyhow!("no session"))?.to_string();
        *self.session.lock().unwrap_or_else(|p| p.into_inner()) = Some((session, member_id));
        Ok(serde_json::from_value(answer["device"].clone())?)
    }

    /// The session's token (the event stream is opened with it).
    pub fn session(&self) -> Option<String> {
        self.session.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|(s, _)| s.clone())
    }

    /// A call with the session; signed in again once if the server says it ended.
    fn call<R: DeserializeOwned>(&self, method: &str, path: &str, body: Option<Value>) -> anyhow::Result<R> {
        let session = self.session().ok_or_else(|| anyhow::anyhow!("not signed in"))?;
        match self.raw(method, path, body.clone(), Some(&session)) {
            Err(e) if code_of(&e) == Some("device_session") => {
                self.sign_in()?;
                self.raw(method, path, body, self.session().as_deref())
            }
            other => other,
        }
    }

    pub fn devices(&self) -> anyhow::Result<Devices> {
        self.call("GET", "", None)
    }

    pub fn rename(&self, name: &str) -> anyhow::Result<Device> {
        let v: Value = self.call("PATCH", &format!("/{}", self.id()), Some(json!({ "name": name })))?;
        self.set_name(name);
        Ok(serde_json::from_value(v["device"].clone())?)
    }

    pub fn approve(&self, target: &DeviceId, epoch: u32, envelope: &Envelope) -> anyhow::Result<Device> {
        let v: Value = self.call("POST", &format!("/{target}/approve"), Some(json!({ "epoch": epoch, "sealed_key": envelope.sealed_key, "signature": envelope.signature })))?;
        Ok(serde_json::from_value(v["device"].clone())?)
    }

    /// Removes `target`; `envelopes`: the next epoch's key sealed to each remaining approved device (none for a pending one).
    pub fn remove(&self, target: &DeviceId, rotation: Option<(u32, Vec<(DeviceId, Envelope)>)>) -> anyhow::Result<u32> {
        let body = rotation.map(|(epoch, envelopes)| {
            json!({ "epoch": epoch, "envelopes": envelopes.iter().map(|(d, e)| json!({ "device_id": d, "sealed_key": e.sealed_key, "signature": e.signature })).collect::<Vec<_>>() })
        });
        let v: Value = self.call("DELETE", &format!("/{target}"), body)?;
        Ok(v["epoch"].as_u64().unwrap_or(0) as u32)
    }

    pub fn put_first_key(&self, epoch: u32, envelope: &Envelope) -> anyhow::Result<u32> {
        let v: Value = self.call("PUT", "/key", Some(json!({ "epoch": epoch, "sealed_key": envelope.sealed_key, "signature": envelope.signature })))?;
        Ok(v["epoch"].as_u64().unwrap_or(0) as u32)
    }

    /// The ring sealed to this device, with who sealed it and their signature.
    pub fn key_sealed(&self) -> anyhow::Result<Sealed> {
        let v: Value = self.call("GET", "/key", None)?;
        Ok(serde_json::from_value(v)?)
    }

    pub fn start_over(&self, epoch: u32, envelope: &Envelope) -> anyhow::Result<u32> {
        let v: Value = self.call("POST", "/start-over", Some(json!({ "epoch": epoch, "sealed_key": envelope.sealed_key, "signature": envelope.signature })))?;
        Ok(v["epoch"].as_u64().unwrap_or(0) as u32)
    }

    /// One step of a comparison with `device`: "commit", "nonce" or "reveal", a base64url value of 32 bytes.
    pub fn pairing_step(&self, device: &DeviceId, step: &str, value: &str) -> anyhow::Result<()> {
        self.call::<Value>("POST", "/pairing", Some(json!({ "device": device, "step": step, "value": value }))).map(|_| ())
    }

    /// The comparisons this device takes part in.
    pub fn pairings(&self) -> anyhow::Result<Vec<Pairing>> {
        let v: Value = self.call("GET", "/pairing", None)?;
        Ok(serde_json::from_value(v["pairings"].clone())?)
    }

    pub fn mailbox(&self, since: u64, kind: Option<&str>) -> anyhow::Result<Page> {
        let kind = kind.map(|k| format!("&kind={k}")).unwrap_or_default();
        // At most 50 items a page: at 16 KB each, a page stays under the reader's limit (review B08).
        self.call("GET", &format!("/mailbox?since={since}&limit=50{kind}"), None)
    }

    pub fn put_item(&self, kind: &str, id: &str, version: u32, epoch: u32, ciphertext: &str, ttl_days: Option<u32>) -> anyhow::Result<Item> {
        let mut body = json!({ "version": version, "epoch": epoch, "ciphertext": ciphertext });
        if let Some(ttl) = ttl_days {
            body["ttl_days"] = json!(ttl);
        }
        let v: Value = self.call("PUT", &format!("/mailbox/{kind}/{id}"), Some(body))?;
        Ok(serde_json::from_value(v["item"].clone())?)
    }

    pub fn delete_item(&self, kind: &str, id: &str, version: u32) -> anyhow::Result<Item> {
        let v: Value = self.call("DELETE", &format!("/mailbox/{kind}/{id}?version={version}"), None)?;
        Ok(serde_json::from_value(v["item"].clone())?)
    }

    /// Sends a direct message (`to`: a device, or every other approved device with `None`).
    pub fn send_message(&self, to: Option<&DeviceId>, epoch: u32, ciphertext: &str) -> anyhow::Result<Value> {
        let to = to.map_or_else(|| "*".to_string(), |d| d.to_string());
        self.call("POST", "/messages", Some(json!({ "to": to, "epoch": epoch, "ciphertext": ciphertext })))
    }

    pub fn messages(&self) -> anyhow::Result<Vec<Message>> {
        let v: Value = self.call("GET", "/messages", None)?;
        Ok(serde_json::from_value(v["messages"].clone())?)
    }
}

/// An event of the device's stream (`GET /n4n0/devices/events`).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    MailboxChanged { kind: String, id: String, version: u32, seq: u64, deleted: bool },
    DevicesChanged,
    KeyChanged { epoch: u32 },
    Message(Message),
    Removed,
    /// A comparison this device takes part in moved on.
    PairingChanged,
    /// Another device started over: every other device is pending again.
    DevicesReset { by: String, name: String, platform: String, at: String },
    /// A kind this version does not know: ignored, never an error.
    Other,
}

impl Event {
    pub fn parse(name: &str, data: &str) -> Self {
        let v: Value = serde_json::from_str(data).unwrap_or(Value::Null);
        match name {
            "mailbox_changed" => Event::MailboxChanged {
                kind: v["kind"].as_str().unwrap_or_default().to_string(),
                id: v["id"].as_str().unwrap_or_default().to_string(),
                version: v["version"].as_u64().unwrap_or(0) as u32,
                seq: v["seq"].as_u64().unwrap_or(0),
                deleted: v["deleted"].as_bool().unwrap_or(false),
            },
            "devices_changed" => Event::DevicesChanged,
            "key_changed" => Event::KeyChanged { epoch: v["epoch"].as_u64().unwrap_or(0) as u32 },
            "message" => serde_json::from_value(v).map(Event::Message).unwrap_or(Event::Other),
            "removed" => Event::Removed,
            "pairing_changed" => Event::PairingChanged,
            "devices_reset" => Event::DevicesReset {
                by: v["by"].as_str().unwrap_or_default().to_string(),
                name: v["name"].as_str().unwrap_or_default().to_string(),
                platform: v["platform"].as_str().unwrap_or_default().to_string(),
                at: v["at"].as_str().unwrap_or_default().to_string(),
            },
            _ => Event::Other,
        }
    }
}
