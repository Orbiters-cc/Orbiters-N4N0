//! An in-memory stand-in for the server's `/n4n0/devices` (the contract in `contracts/Docs/n4n0-devices.md`, the real one in the
//! server's `services/n4n0/devices`), for tests that run two or more devices of the real code in one process. It checks what the
//! server checks (possession signatures, sessions, approval, epochs, compare-and-set, caps) and keeps each device's events in a
//! queue instead of a stream. Never used by a build that people run.

use crate::api::Transport;
use crate::ids::{from_b64u, DeviceId};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
struct Device {
    id: String,
    name: String,
    platform: String,
    state: String,
    approved_by: Option<String>,
    reset_by: Option<String>,
}

/// A comparison of codes: (approver, commit, nonce, reveal), base64url.
#[derive(Clone, Debug, Default)]
pub struct Pairing {
    pub approver: String,
    pub commit: String,
    pub nonce: Option<String>,
    pub reveal: Option<String>,
}

#[derive(Clone, Debug)]
struct Item {
    kind: String,
    id: String,
    version: u64,
    epoch: u64,
    ciphertext: Option<String>,
    seq: u64,
    deleted: bool,
}

#[derive(Default)]
struct Member {
    devices: Vec<Device>,
    /// By device: (epoch, sealed key, signature, sealer).
    envelopes: HashMap<String, (u64, String, String, String)>,
    epoch: u64,
    seq: u64,
    items: BTreeMap<(String, String), Item>,
    /// By pending device.
    pairings: HashMap<String, Pairing>,
}

#[derive(Default)]
pub struct State {
    members: HashMap<u64, Member>,
    challenges: HashMap<(u64, String), String>,
    sessions: HashMap<String, (u64, String)>,
    events: HashMap<(u64, String), Vec<(String, Value)>>,
    next: u64,
    /// Calls refused as if the network were down (tests of a device away).
    pub offline: bool,
}

/// The fake server, shared by every device of a test.
#[derive(Clone, Default)]
pub struct Server(pub Arc<Mutex<State>>);

/// One device's way to the fake server, signed in as `member`.
pub struct Fake {
    server: Server,
    member: u64,
}

impl Server {
    pub fn transport(&self, member: u64) -> Fake {
        Fake { server: self.clone(), member }
    }

    /// The events a device's stream would have carried since last asked.
    pub fn events(&self, member: u64, device: &DeviceId) -> Vec<(String, Value)> {
        self.0.lock().unwrap().events.remove(&(member, device.to_string())).unwrap_or_default()
    }

    /// Tests: the comparison of a pending device as the server holds it, changed by `f` (a server in the middle).
    pub fn tamper(&self, member: u64, pending: &DeviceId, f: impl FnOnce(&mut Pairing)) {
        let mut s = self.0.lock().unwrap();
        if let Some(p) = s.members.get_mut(&member).and_then(|m| m.pairings.get_mut(&pending.to_string())) {
            f(p);
        }
    }

    /// Tests: the key the server hands `device` replaced (a server that is not honest).
    pub fn set_envelope(&self, member: u64, device: &DeviceId, epoch: u64, sealed: &str, signature: &str, sealer: &DeviceId) {
        let mut s = self.0.lock().unwrap();
        if let Some(m) = s.members.get_mut(&member) {
            m.envelopes.insert(device.to_string(), (epoch, sealed.into(), signature.into(), sealer.to_string()));
        }
    }

    /// Tests: a device the server lists as approved that no device of the member added (a server that is not honest).
    pub fn inject_approved(&self, member: u64, device: &DeviceId) {
        let mut s = self.0.lock().unwrap();
        if let Some(m) = s.members.get_mut(&member) {
            m.devices.push(Device { id: device.to_string(), name: "Injected".into(), platform: "windows".into(), state: "approved".into(), approved_by: None, reset_by: None });
        }
    }

    pub fn set_offline(&self, offline: bool) {
        self.0.lock().unwrap().offline = offline;
    }

    /// What the server stores of a member's mailbox: (kind, id, ciphertext) — for "the server reads none of it" checks.
    pub fn stored(&self, member: u64) -> Vec<(String, String, Option<String>)> {
        let s = self.0.lock().unwrap();
        s.members.get(&member).map(|m| m.items.values().map(|i| (i.kind.clone(), i.id.clone(), i.ciphertext.clone())).collect()).unwrap_or_default()
    }
}

fn err(status: u16, code: &str) -> (u16, Value) {
    (status, json!({ "code": code, "message": code }))
}

fn shown(d: &Device, caller: &str) -> Value {
    json!({ "device_id": d.id, "name": d.name, "platform": d.platform, "state": d.state, "approved_by": d.approved_by, "this": d.id == caller, "reset_by": d.reset_by, "reset_at": d.reset_by.as_ref().map(|_| "2026-11-30T00:00:00Z") })
}

fn item_json(i: &Item) -> Value {
    json!({ "kind": i.kind, "id": i.id, "version": i.version, "epoch": i.epoch, "ciphertext": if i.deleted { Value::Null } else { json!(i.ciphertext) }, "seq": i.seq, "deleted": i.deleted })
}

impl State {
    fn publish(&mut self, member: u64, event: &str, data: Value, to: Option<&str>, except: Option<&str>) {
        let ids: Vec<String> = self.members.get(&member).map(|m| m.devices.iter().map(|d| d.id.clone()).collect()).unwrap_or_default();
        for id in ids {
            if to.is_some_and(|t| t != id) || except.is_some_and(|e| e == id) {
                continue;
            }
            self.events.entry((member, id)).or_default().push((event.to_string(), data.clone()));
        }
    }

    fn verify(&mut self, member: u64, body: &Value) -> Result<String, (u16, Value)> {
        let device = body["device_id"].as_str().unwrap_or_default().to_string();
        let nonce = body["nonce"].as_str().unwrap_or_default();
        let expected = self.challenges.remove(&(member, device.clone())).ok_or_else(|| err(401, "unauthorized"))?;
        if expected != nonce {
            return Err(err(401, "unauthorized"));
        }
        let id: DeviceId = device.parse().map_err(|_| err(400, "bad_request"))?;
        let key = ed25519_dalek::VerifyingKey::from_bytes(id.as_bytes()).map_err(|_| err(401, "unauthorized"))?;
        let signature = from_b64u(body["signature"].as_str().unwrap_or_default()).map_err(|_| err(401, "unauthorized"))?;
        let signature = ed25519_dalek::Signature::from_slice(&signature).map_err(|_| err(401, "unauthorized"))?;
        let message = format!("orbiters-device/1 session\n{member}\n{device}\n{nonce}");
        key.verify_strict(message.as_bytes(), &signature).map_err(|_| err(401, "unauthorized"))?;
        Ok(device)
    }

    fn open_session(&mut self, member: u64, device: &str) -> String {
        self.next += 1;
        let token = format!("session-{}-{}", self.next, device);
        self.sessions.insert(token.clone(), (member, device.to_string()));
        token
    }

    fn handle(&mut self, member: u64, method: &str, path: &str, session: Option<&str>, body: Value) -> (u16, Value) {
        if self.offline {
            return (0, Value::Null);
        }
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let q: HashMap<&str, &str> = query.split('&').filter_map(|p| p.split_once('=')).collect();
        match (method, path) {
            ("POST", "/challenge") => {
                self.next += 1;
                let nonce = format!("nonce{}", self.next);
                self.challenges.insert((member, body["device_id"].as_str().unwrap_or_default().to_string()), nonce.clone());
                return (200, json!({ "nonce": nonce, "expires_in": 300, "member_id": member }));
            }
            ("POST", "") => {
                let device = match self.verify(member, &body) {
                    Ok(d) => d,
                    Err(e) => return e,
                };
                let m = self.members.entry(member).or_default();
                let (status, first) = if m.devices.iter().any(|d| d.id == device) {
                    (200, false)
                } else {
                    let any = m.devices.iter().any(|d| d.state == "approved");
                    m.devices.push(Device { id: device.clone(), name: body["name"].as_str().unwrap_or_default().into(), platform: body["platform"].as_str().unwrap_or_default().into(), state: if any { "pending" } else { "approved" }.into(), approved_by: None, reset_by: None });
                    (201, !any)
                };
                let d = self.members[&member].devices.iter().find(|d| d.id == device).cloned().unwrap();
                if status == 201 {
                    self.publish(member, "devices_changed", json!({}), None, None);
                }
                let token = self.open_session(member, &device);
                return (status, json!({ "device": shown(&d, &device), "session": token, "member_id": member, "first": first }));
            }
            ("POST", "/session") => {
                let device = match self.verify(member, &body) {
                    Ok(d) => d,
                    Err(e) => return e,
                };
                let Some(d) = self.members.get(&member).and_then(|m| m.devices.iter().find(|d| d.id == device)).cloned() else { return err(404, "not_found") };
                let token = self.open_session(member, &device);
                return (200, json!({ "session": token, "member_id": member, "device": shown(&d, &device) }));
            }
            _ => {}
        }
        let Some((m_id, caller)) = session.and_then(|s| self.sessions.get(s)).cloned() else { return err(401, "device_session") };
        if m_id != member || !self.members.get(&member).is_some_and(|m| m.devices.iter().any(|d| d.id == caller)) {
            return err(401, "device_session");
        }
        let approved = self.members[&member].devices.iter().any(|d| d.id == caller && d.state == "approved");
        let m = self.members.get_mut(&member).unwrap();
        let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        match (method, segments.as_slice()) {
            ("GET", [""]) => (200, json!({ "devices": m.devices.iter().map(|d| shown(d, &caller)).collect::<Vec<_>>(), "epoch": m.epoch, "this": caller })),
            ("GET", ["key"]) => match (approved, m.envelopes.get(&caller)) {
                (false, _) => err(403, "not_approved"),
                (true, None) => err(404, "not_found"),
                (true, Some((epoch, sealed, signature, sealer))) => (200, json!({ "epoch": epoch, "sealed_key": sealed, "signature": signature, "sealer": sealer })),
            },
            ("PUT", ["key"]) => {
                let others = m.devices.iter().any(|d| d.state == "approved" && d.id != caller);
                if !approved || others || m.envelopes.contains_key(&caller) || body["epoch"].as_u64() != Some(m.epoch + 1) {
                    return err(409, "epoch_conflict");
                }
                m.epoch += 1;
                m.items.clear();
                m.envelopes.insert(caller.clone(), (m.epoch, body["sealed_key"].as_str().unwrap_or_default().into(), body["signature"].as_str().unwrap_or_default().into(), caller.clone()));
                let epoch = m.epoch;
                self.publish(member, "key_changed", json!({ "epoch": epoch }), None, None);
                (200, json!({ "epoch": epoch }))
            }
            ("POST", [target, "approve"]) => {
                if !approved {
                    return err(403, "not_approved");
                }
                let epoch = m.epoch;
                let Some(d) = m.devices.iter_mut().find(|d| d.id == *target) else { return err(404, "not_found") };
                if d.state != "pending" {
                    return err(400, "bad_request");
                }
                if body["epoch"].as_u64() != Some(epoch) || epoch == 0 {
                    return err(409, "epoch_conflict");
                }
                let target_id = d.id.clone();
                if !m.pairings.get(&target_id).is_some_and(|p| p.approver == caller && p.reveal.is_some()) {
                    return err(409, "pairing_required");
                }
                let d = m.devices.iter_mut().find(|d| d.id == target_id).unwrap();
                d.state = "approved".into();
                d.approved_by = Some(caller.clone());
                d.reset_by = None;
                let d = d.clone();
                m.envelopes.insert(d.id.clone(), (epoch, body["sealed_key"].as_str().unwrap_or_default().into(), body["signature"].as_str().unwrap_or_default().into(), caller.clone()));
                self.publish(member, "devices_changed", json!({}), None, None);
                (200, json!({ "device": shown(&d, &caller) }))
            }
            ("DELETE", [target]) => {
                let target = target.to_string();
                let Some(t) = m.devices.iter().find(|d| d.id == target).cloned() else { return err(404, "not_found") };
                if !approved && caller != target {
                    return err(403, "not_approved");
                }
                if t.state == "approved" {
                    let remaining: Vec<String> = m.devices.iter().filter(|d| d.state == "approved" && d.id != target).map(|d| d.id.clone()).collect();
                    if remaining.is_empty() {
                        m.items.clear();
                        m.envelopes.clear();
                    } else {
                        let envelopes = body["envelopes"].as_array().cloned().unwrap_or_default();
                        let given: Vec<String> = envelopes.iter().filter_map(|e| e["device_id"].as_str().map(str::to_string)).collect();
                        let mut a = given.clone();
                        a.sort();
                        a.dedup();
                        let mut b = remaining.clone();
                        b.sort();
                        if body["epoch"].as_u64() != Some(m.epoch + 1) || a != b || a.len() != given.len() {
                            return err(409, "epoch_conflict");
                        }
                        m.epoch += 1;
                        for e in envelopes {
                            m.envelopes.insert(e["device_id"].as_str().unwrap().into(), (m.epoch, e["sealed_key"].as_str().unwrap_or_default().into(), e["signature"].as_str().unwrap_or_default().into(), caller.clone()));
                        }
                    }
                }
                m.envelopes.remove(&target);
                m.devices.retain(|d| d.id != target);
                if let Some(link) = m.items.get_mut(&("link".to_string(), target.clone())) {
                    m.seq += 1;
                    link.version += 1;
                    link.seq = m.seq;
                    link.deleted = true;
                    link.ciphertext = None;
                }
                let epoch = m.epoch;
                self.sessions.retain(|_, (mm, d)| !(*mm == member && *d == target));
                self.events.entry((member, target.clone())).or_default().push(("removed".into(), json!({})));
                self.publish(member, "devices_changed", json!({}), None, None);
                self.publish(member, "key_changed", json!({ "epoch": epoch }), None, None);
                (200, json!({ "epoch": epoch }))
            }
            ("POST", ["start-over"]) => {
                if body["epoch"].as_u64() != Some(m.epoch + 1) {
                    return err(409, "epoch_conflict");
                }
                m.epoch += 1;
                for d in &mut m.devices {
                    d.state = if d.id == caller { "approved" } else { "pending" }.into();
                    d.approved_by = None;
                    if d.id != caller {
                        d.reset_by = Some(caller.clone());
                    }
                }
                m.envelopes.clear();
                m.items.clear();
                m.pairings.clear();
                m.envelopes.insert(caller.clone(), (m.epoch, body["sealed_key"].as_str().unwrap_or_default().into(), body["signature"].as_str().unwrap_or_default().into(), caller.clone()));
                let epoch = m.epoch;
                let by = m.devices.iter().find(|d| d.id == caller).cloned().unwrap();
                self.publish(member, "devices_reset", json!({ "by": by.id, "name": by.name, "platform": by.platform, "at": "2026-11-30T00:00:00Z" }), None, Some(&caller));
                self.publish(member, "devices_changed", json!({}), None, None);
                self.publish(member, "key_changed", json!({ "epoch": epoch }), None, None);
                (200, json!({ "epoch": epoch }))
            }
            ("PATCH", [target]) => {
                if *target != caller {
                    return err(400, "bad_request");
                }
                let d = m.devices.iter_mut().find(|d| d.id == caller).unwrap();
                d.name = body["name"].as_str().unwrap_or_default().into();
                let d = d.clone();
                (200, json!({ "device": shown(&d, &caller) }))
            }
            ("GET", ["pairing"]) => {
                let list: Vec<Value> = m.pairings.iter().filter(|(pending, p)| **pending == caller || p.approver == caller).map(|(pending, p)| json!({ "device": pending, "approver": p.approver, "commit": p.commit, "nonce": p.nonce, "reveal": p.reveal })).collect();
                (200, json!({ "pairings": list }))
            }
            ("POST", ["pairing"]) => {
                let other = body["device"].as_str().unwrap_or_default().to_string();
                let value = body["value"].as_str().unwrap_or_default().to_string();
                let Some(other_row) = m.devices.iter().find(|d| d.id == other).cloned() else { return err(404, "not_found") };
                let (pending, approver) = match body["step"].as_str() {
                    Some("commit") => {
                        if !approved {
                            return err(403, "not_approved");
                        }
                        if other_row.state != "pending" {
                            return err(400, "bad_request");
                        }
                        m.pairings.insert(other.clone(), Pairing { approver: caller.clone(), commit: value, nonce: None, reveal: None });
                        (other, caller.clone())
                    }
                    Some("nonce") => {
                        let Some(p) = m.pairings.get_mut(&caller) else { return err(404, "not_found") };
                        if p.approver != other || p.nonce.is_some() {
                            return err(409, "pairing_order");
                        }
                        p.nonce = Some(value);
                        (caller.clone(), other)
                    }
                    Some("reveal") => {
                        let Some(p) = m.pairings.get_mut(&other) else { return err(404, "not_found") };
                        if p.approver != caller || p.nonce.is_none() || p.reveal.is_some() {
                            return err(409, "pairing_order");
                        }
                        let ok = (|| -> Option<bool> {
                            let reveal: [u8; 32] = from_b64u(&value).ok()?.try_into().ok()?;
                            let commit = crate::pairing::commitment(&caller.parse().ok()?, &other.parse().ok()?, &reveal);
                            Some(crate::ids::b64u(&commit) == p.commit)
                        })()
                        .unwrap_or(false);
                        if !ok {
                            m.pairings.remove(&other);
                            return err(409, "pairing_failed");
                        }
                        p.reveal = Some(value);
                        (other, caller.clone())
                    }
                    _ => return err(400, "bad_request"),
                };
                self.publish(member, "pairing_changed", json!({}), Some(&pending), None);
                self.publish(member, "pairing_changed", json!({}), Some(&approver), None);
                (200, json!({}))
            }
            (_, ["mailbox", ..]) if !approved => err(403, "not_approved"),
            ("GET", ["mailbox"]) => {
                let since: u64 = q.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
                let limit: usize = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(500);
                let mut items: Vec<&Item> = m.items.values().filter(|i| i.seq > since && q.get("kind").is_none_or(|k| *k == i.kind)).collect();
                items.sort_by_key(|i| i.seq);
                let more = items.len() > limit;
                let page: Vec<Value> = items.iter().take(limit).map(|i| item_json(i)).collect();
                let cursor = page.last().and_then(|i| i["seq"].as_u64()).unwrap_or(since);
                (200, json!({ "items": page, "cursor": cursor, "more": more }))
            }
            ("PUT", ["mailbox", kind, id]) => {
                if body["epoch"].as_u64() != Some(m.epoch) {
                    return err(409, "epoch_conflict");
                }
                if *kind == "link" && *id != caller {
                    return err(400, "bad_request");
                }
                let ciphertext = body["ciphertext"].as_str().unwrap_or_default().to_string();
                if from_b64u(&ciphertext).map_or(true, |b| b.len() > 16 * 1024) {
                    return err(413, "item_too_large");
                }
                let key = (kind.to_string(), id.to_string());
                let stored = m.items.get(&key).map_or(0, |i| i.version);
                if body["version"].as_u64() != Some(stored + 1) {
                    let item = m.items.get(&key).map(item_json);
                    return (409, json!({ "code": "version_conflict", "message": "conflict", "item": item }));
                }
                m.seq += 1;
                let item = Item { kind: kind.to_string(), id: id.to_string(), version: stored + 1, epoch: m.epoch, ciphertext: Some(ciphertext), seq: m.seq, deleted: false };
                m.items.insert(key, item.clone());
                self.publish(member, "mailbox_changed", json!({ "kind": item.kind, "id": item.id, "version": item.version, "seq": item.seq, "deleted": false }), None, Some(&caller));
                (200, json!({ "item": item_json(&item) }))
            }
            ("POST", ["messages"]) => {
                let to = body["to"].as_str().unwrap_or_default().to_string();
                let targets: Vec<String> = m.devices.iter().filter(|d| d.state == "approved" && d.id != caller && (to == "*" || d.id == to)).map(|d| d.id.clone()).collect();
                let message = json!({ "id": format!("m{}", m.seq), "from": caller, "epoch": body["epoch"], "ciphertext": body["ciphertext"] });
                for t in &targets {
                    self.publish(member, "message", message.clone(), Some(t), None);
                }
                (200, json!({ "id": message["id"], "delivered": targets.len(), "queued": 0 }))
            }
            _ => err(404, "not_found"),
        }
    }
}

impl Transport for Fake {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)> {
        let session = headers.iter().find(|(k, _)| *k == "X-Orbiters-Device-Session").map(|(_, v)| *v);
        let body: Value = body.map(|b| serde_json::from_slice(b)).transpose()?.unwrap_or(Value::Null);
        let (status, answer) = self.server.0.lock().unwrap().handle(self.member, method, path, session, body);
        anyhow::ensure!(status != 0, "the server cannot be reached");
        Ok((status, serde_json::to_vec(&answer)?))
    }
}
