//! My devices (stream F of 2026-11-30, contracts `Docs/n4n0-devices.md`): this app among the member's other Orbiters apps. The
//! service keeps the device key and the sync key ring in sealed files, follows the device's event stream from Orbiters, and
//! carries through the encrypted mailbox ([`orbiters_sync`]) what one device did to the others: a dismissed boop, an invite or a
//! request received (shown on every device) and hidden (hidden everywhere, and at VRChat by a device that has a session), and the
//! friend alerts (one list on every device). Off until Settings, My devices, switches it on ([`DevicesSettings::sync`]).
//!
//! What a device writes is only what changed here: what another device wrote is applied, never written back unchanged.

use super::{Controller, NoticeKind, Shared};
use crate::state::Snapshot;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::launcher::{Invite, Source};
use orbiters_core::locks::*;
use orbiters_i18n::{fill, tr};
use orbiters_n4n0_core::watches::Watch;
use orbiters_sync::api::{Client, Event, Identity, Transport};
use orbiters_sync::replica::{Change, Replica, Saved, Standing};
use orbiters_sync::{pairing_code, DeviceId, DeviceKey, KeyRing};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long an invite stays in the mailbox (VRChat's own expire sooner).
const INVITE_TTL_DAYS: u32 = 3;
const STREAM_IDLE: Duration = Duration::from_secs(70);
const EVENT_MOST: usize = 64 * 1024;
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_MOST: Duration = Duration::from_secs(300);

pub use crate::devices::{name_of, platform, platform_name, Command, Shown, State, Status};

/// Something done here that the other devices should know.
#[derive(Clone, Debug, PartialEq)]
enum Note {
    Dismissed { source: String },
    InviteReceived { invite: Invite, account: String },
    InviteHidden { id: String, at_vrchat: bool },
    Watches(Vec<Watch>),
}

/// A transport of any kind (the service's HTTPS client, a test's fake server).
pub struct AnyTransport(pub Box<dyn Transport>);

impl Transport for AnyTransport {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)> {
        self.0.call(method, path, headers, body)
    }
}

type Shared2 = Arc<Mutex<Replica<AnyTransport>>>;

#[derive(Default)]
pub(super) struct Runtime {
    replica: Option<Shared2>,
    /// What waits to be written (kept while no replica is ready).
    notes: Vec<Note>,
    /// The stream thread's number, and whether it is to stop.
    stream: u64,
    stop: bool,
    /// Pending devices already announced (tray notice), by id.
    announced: Vec<String>,
}

/// The service's HTTPS way to `/n4n0/devices`, with the member's credential.
struct Https {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl Transport for Https {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)> {
        let mut request = ureq::http::Request::builder().method(method).uri(format!("{}{path}", self.base)).header("Authorization", format!("Bearer {}", self.token)); // i18n: not shown (a header)
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        let mut response = self.agent.run(request.body(body.map(<[u8]>::to_vec).unwrap_or_default())?)?;
        let status = response.status().as_u16();
        let bytes = response.body_mut().with_config().limit(1 << 20).read_to_vec()?;
        Ok((status, bytes))
    }
}

fn https(api: &orbiters_core::account::Api, token: &str) -> Https {
    let config = ureq::Agent::config_builder().http_status_as_error(false).middleware(orbiters_core::origin::guard).tls_config(orbiters_core::http_tls()).timeout_global(Some(Duration::from_secs(20))).build();
    Https { base: api.url("n4n0/devices"), token: token.to_string(), agent: config.into() }
}

/// Where the device key and the kept state are (sealed for this user): none in tests.
fn file(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(orbiters_core::paths::config_dir().join(name))
}

const KEY_ENTROPY: &[u8] = b"orbiters-device-key"; // i18n: not shown (a seal's label)
const STATE_ENTROPY: &[u8] = b"orbiters-devices-state"; // i18n: not shown (a seal's label)

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    ring: Option<String>,
    saved: Saved,
}

/// This install's device key, made on first use and kept sealed. `None` when it cannot be kept (then no device is made: a key
/// that changes at each start would be a new device each time).
fn device_key() -> Option<DeviceKey> {
    let Some(path) = file("device-key.bin") else { return Some(DeviceKey::generate()) }; // i18n: not shown (a file name)
    match orbiters_core::sealed::read::<String>(&path, KEY_ENTROPY) {
        Ok(Some(mut text)) => {
            let key = orbiters_sync::ids::from_b64u(&text).ok().and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok()).map(|b| DeviceKey::from_bytes(&b));
            zeroize::Zeroize::zeroize(&mut text);
            key
        }
        Ok(None) => {
            let key = DeviceKey::generate();
            let mut text = orbiters_sync::ids::b64u(key.to_bytes().as_ref());
            let written = orbiters_core::sealed::write(&path, &text, KEY_ENTROPY);
            zeroize::Zeroize::zeroize(&mut text);
            written.map_err(|e| orbiters_core::log_warn!("devices: the device key could not be kept ({e:#})", e = e)).ok().map(|_| key) // i18n: not shown (the log)
        }
        Err(e) => {
            orbiters_core::log_warn!("devices: the device key could not be read ({e:#})", e = e); // i18n: not shown (the log)
            None
        }
    }
}

fn load_kept() -> (Option<KeyRing>, Saved) {
    let kept: Kept = file("devices-state.bin").and_then(|p| orbiters_core::sealed::read(&p, STATE_ENTROPY).ok().flatten()).unwrap_or_default(); // i18n: not shown (a file name)
    let ring = kept.ring.and_then(|r| orbiters_sync::ids::from_b64u(&r).ok()).and_then(|b| KeyRing::import(&b).ok());
    (ring, kept.saved)
}

fn save_kept<T: Transport>(replica: &Replica<T>) {
    let Some(path) = file("devices-state.bin") else { return }; // i18n: not shown (a file name)
    let mut kept = Kept { ring: replica.ring().map(|r| orbiters_sync::ids::b64u(&r.export())), saved: replica.saved().clone() };
    orbiters_core::sealed::write(&path, &kept, STATE_ENTROPY).or_log("the devices' state could not be kept");
    if let Some(ring) = kept.ring.as_mut() {
        zeroize::Zeroize::zeroize(ring);
    }
}

/// The key a friend alert has on every device (its local number differs from device to device).
fn watch_source(w: &Watch) -> String {
    format!("{}|{}|{}", w.account, w.friend, w.made_at) // i18n: not shown (a key)
}

fn watch_body(w: &Watch) -> Value {
    let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.remove("id");
    }
    v
}

/// The VRChat account whose list is on show here, if one is signed in.
fn shown_account(s: &Snapshot) -> Option<String> {
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } => Some(user_id.clone()),
        _ => None,
    }
}

impl Controller {
    /// Starts the devices' thread: it does nothing while My devices is off or nobody is signed in to Orbiters.
    pub(super) fn start_devices(self: &Shared) {
        let ctl = self.clone();
        let rest = self.rest("devices", |s| (s.settings.devices.sync, s.account.member.clone(), s.settings.devices.name.clone())); // i18n: not shown (a loop's name)
        std::thread::Builder::new()
            .name("devices".into()) // i18n: not shown (a thread's name)
            .spawn(move || {
                let mut failures = 0u32;
                loop {
                    if ctl.devices.locked().stop {
                        return;
                    }
                    let pause = match ctl.devices_turn() {
                        Ok(again) => {
                            failures = 0;
                            again
                        }
                        Err(e) => {
                            failures += 1;
                            orbiters_core::log_warn!("devices: {e:#}", e = e); // i18n: not shown (the log)
                            Some(RETRY_FIRST.saturating_mul(1 << (failures - 1).min(6)).min(RETRY_MOST))
                        }
                    };
                    rest.wait(pause);
                }
            })
            .or_log("a thread could not be started");
    }

    /// One turn: off, signed out, or connected and following the device's stream until it ends. When to turn again on its own
    /// (a stream that ended while still wanted is opened again; otherwise only a change of the switch, the member or the name).
    fn devices_turn(self: &Shared) -> anyhow::Result<Option<Duration>> {
        let snap = self.view();
        if !snap.settings.devices.sync {
            self.devices_drop(State::Off);
            return Ok(None);
        }
        let epoch = self.identity_epoch();
        let Some((api, token)) = self.account_api().filter(|_| self.identity_epoch() == epoch) else {
            self.devices_drop(State::SignedOut);
            return Ok(None);
        };
        let Some(key) = device_key() else {
            self.devices_drop(State::Unavailable(tr("This computer could not keep the device key safely.").to_string()));
            return Ok(None);
        };
        self.update_if(|s| {
            let before = s.devices.state.clone();
            if !matches!(before, State::Ready | State::Pending) {
                s.devices.state = State::Connecting;
            }
            before != s.devices.state
        });
        let identity = Identity { name: name_of(&snap.settings.devices.name), platform: platform().into(), app_version: orbiters_core::app_version().into() };
        let (ring, saved) = load_kept();
        let mut replica = Replica::new(Client::new(AnyTransport(Box::new(https(&api, &token))), key, identity), ring, saved);
        let standing = replica.connect().map_err(|e| {
            self.devices_drop(State::Unavailable(tr("Orbiters can't be reached for your devices right now.").to_string()));
            e
        })?;
        let shared = Arc::new(Mutex::new(replica));
        let number = {
            let mut rt = self.devices.locked();
            rt.replica = Some(shared.clone());
            rt.stream += 1;
            rt.stream
        };
        self.devices_ready(&shared, standing)?;
        // The stream: every change of another device, until it ends or is no longer wanted.
        let (url, session) = {
            let r = shared.locked();
            (format!("{}/events", api.url("n4n0/devices")), r.session().unwrap_or_default()) // i18n: not shown (a path)
        };
        let still = || {
            let rt = self.devices.locked();
            !rt.stop && rt.stream == number && self.view().settings.devices.sync && self.identity_epoch() == epoch
        };
        let headers = [("X-Orbiters-Device-Session", session.as_str())]; // i18n: not shown (a header)
        let followed = super::event_stream::follow_with(&url, &token, &headers, STREAM_IDLE, EVENT_MOST, still, |name, data| {
            self.devices_event(&shared, Event::parse(name, data));
            true
        })?;
        // Ended by Orbiters (a restart, a proxy, a quiet hour) while still wanted: opened again soon. A stream refused at once is an
        // error above, whose back-off grows (and the server limits how often one opens).
        let _ = followed;
        let wanted = {
            let rt = self.devices.locked();
            !rt.stop && rt.stream == number
        } && self.view().settings.devices.sync;
        Ok(wanted.then_some(RETRY_FIRST))
    }

    /// No replica any more (off, signed out, unreachable): what is shown says why.
    fn devices_drop(&self, state: State) {
        {
            let mut rt = self.devices.locked();
            rt.replica = None;
            rt.stream += 1;
        }
        self.update_if(|s| {
            let next = Status { state: state.clone(), ..Default::default() };
            let changed = s.devices != next;
            s.devices = next;
            changed
        });
    }

    /// Connected: the key fetched (or the codes shown while pending), the mailbox caught up, what waited written.
    fn devices_ready(&self, shared: &Shared2, standing: Standing) -> anyhow::Result<()> {
        let mut replica = shared.locked();
        if standing == Standing::Ready {
            let changes = replica.catch_up(super::unix_ms())?;
            self.devices_apply(&replica, &changes);
            self.devices_flush(&mut replica);
            self.devices_publish_all(&mut replica);
        }
        self.devices_show(&replica, standing)?;
        save_kept(&*replica);
        Ok(())
    }

    /// The devices list as Orbiters has it, and this device's place in it.
    fn devices_show<T: Transport>(&self, replica: &Replica<T>, standing: Standing) -> anyhow::Result<()> {
        let listed = replica.devices()?;
        let me = replica.id();
        let this = listed.devices.iter().find(|d| d.device_id == me);
        let approved: Vec<_> = listed.devices.iter().filter(|d| d.approved() && d.device_id != me).collect();
        let devices: Vec<Shown> = listed
            .devices
            .iter()
            .filter(|d| d.device_id != me)
            .map(|d| Shown { id: d.device_id.to_string(), name: d.name.clone(), platform: d.platform.clone(), last_seen: d.last_seen_at.clone(), pending: !d.approved(), code: (!d.approved()).then(|| pairing_code(&me, &d.device_id)) })
            .collect();
        let codes = if standing == Standing::Pending { approved.iter().map(|d| (d.name.clone(), pairing_code(&d.device_id, &me))).collect() } else { Vec::new() };
        let status = Status {
            state: if standing == Standing::Ready { State::Ready } else { State::Pending },
            this_id: me.to_string(),
            this_name: this.map(|d| d.name.clone()).unwrap_or_default(),
            devices,
            codes,
            busy: false,
        };
        self.devices_announce(&status);
        let mut reset = false;
        self.update_if(|s| {
            // Approved a moment ago, waiting now: another device started over (its owner, or someone with the Orbiters sign-in).
            reset = s.devices.state == State::Ready && status.state == State::Pending;
            let changed = s.devices != status;
            s.devices = status;
            changed
        });
        if reset {
            self.notify(NoticeKind::Warning, tr("Another of your devices started over: this one must be added again from it. If that was not you, change your Orbiters password.").to_string());
        }
        Ok(())
    }

    /// A device waiting for approval that was not announced yet: the system's notification when no window shows (the tray).
    fn devices_announce(&self, status: &Status) {
        if status.state != State::Ready {
            return;
        }
        let fresh: Vec<Shown> = {
            let mut rt = self.devices.locked();
            let fresh: Vec<Shown> = status.devices.iter().filter(|d| d.pending && !rt.announced.contains(&d.id)).cloned().collect();
            rt.announced.extend(fresh.iter().map(|d| d.id.clone()));
            fresh
        };
        for d in fresh {
            let code = d.code.clone().unwrap_or_default();
            let text = fill(&tr("Add {name} ({platform}) to your devices? Its code: {code}. Approve it in Settings, My devices."), &[("name", &d.name), ("platform", &platform_name(&d.platform)), ("code", &code)]);
            let shown = crate::system_notice::here() && crate::system_notice::show(&tr("A new device asks to join"), &text).map_err(|e| orbiters_core::log_warn!("devices: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
            if !shown {
                self.notify(NoticeKind::Info, text);
            }
        }
    }

    /// One event of the device's stream.
    fn devices_event(&self, shared: &Shared2, event: Event) {
        let mut replica = shared.locked();
        let done = match event {
            Event::MailboxChanged { .. } => replica.catch_up(super::unix_ms()).map(|changes| self.devices_apply(&replica, &changes)),
            Event::DevicesChanged | Event::KeyChanged { .. } => replica.refresh_key().and_then(|standing| {
                if standing == Standing::Ready {
                    let changes = replica.catch_up(super::unix_ms())?;
                    self.devices_apply(&replica, &changes);
                    self.devices_flush(&mut replica);
                }
                self.devices_show(&replica, standing)
            }),
            Event::Removed => {
                drop(replica);
                self.devices_drop(State::Unavailable(tr("This device was removed from your devices. Turn My devices off and on to ask to join again.").to_string()));
                return;
            }
            // Direct messages have no use yet (stream L and later ones); unknown events are ignored.
            Event::Message(_) | Event::Other => Ok(()),
        };
        if let Err(e) = done {
            orbiters_core::log_warn!("devices: an event could not be followed ({e:#})", e = e); // i18n: not shown (the log)
        }
        // What was noted meanwhile (while this thread held the replica).
        if replica.ring().is_some() {
            self.devices_flush(&mut replica);
        }
        save_kept(&*replica);
    }

    /// What other devices wrote, applied here.
    fn devices_apply<T: Transport>(&self, replica: &Replica<T>, changes: &[Change]) {
        if changes.is_empty() {
            return;
        }
        let mut boops = Vec::new();
        let mut hide_at_vrchat = Vec::new();
        for change in changes {
            let Some(record) = &change.record else { continue };
            match change.kind.as_str() {
                "dismissed" => {
                    if let Some(id) = record.source.strip_prefix("boop:") {
                        boops.push(id.to_string());
                    }
                }
                "invite" if record.deleted && !record.body["at_vrchat"].as_bool().unwrap_or(false) => hide_at_vrchat.push(record.source.clone()),
                _ => {}
            }
        }
        if !boops.is_empty() {
            self.launcher_dismissed_elsewhere(&boops);
        }
        self.devices_merge_invites(replica);
        self.devices_merge_watches(replica, changes);
        // A hide made where VRChat had no session: done at VRChat by this device, if it has one for that account.
        for id in hide_at_vrchat {
            let account = replica.record("invite", &id).and_then(|r| r.body["account"].as_str().map(str::to_string));
            if self.launcher_hide_at_vrchat(&id, account.as_deref()) {
                self.devices_note(Note::InviteHidden { id, at_vrchat: true });
            }
        }
    }

    /// The invites other devices received for the account on show here, in its list; the hidden ones out of it.
    fn devices_merge_invites<T: Transport>(&self, replica: &Replica<T>) {
        let records = replica.records("invite");
        let hidden: Vec<String> = records.iter().filter(|r| r.deleted).map(|r| r.source.clone()).collect();
        let live: Vec<(String, Invite)> = records.iter().filter(|r| !r.deleted).filter_map(|r| Some((r.body["account"].as_str()?.to_string(), serde_json::from_value(r.body["invite"].clone()).ok()?))).collect();
        if self.view().launcher.invites.iter().any(|i| hidden.contains(&i.id)) {
            self.forget_launcher(|l| l.invites.retain(|i| !hidden.contains(&i.id)));
        }
        if let Some(account) = shown_account(&self.view()) {
            let theirs: Vec<Invite> = live.into_iter().filter(|(whose, _)| *whose == account).map(|(_, i)| i).collect();
            if !theirs.is_empty() {
                self.publish_invites_from_devices(&account, &theirs);
            }
        }
    }

    /// The friend alerts other devices changed: one list everywhere (each device keeps its own numbers for them).
    fn devices_merge_watches<T: Transport>(&self, replica: &Replica<T>, changes: &[Change]) {
        if !changes.iter().any(|c| c.kind == "alert") {
            return;
        }
        self.friend_watch_load();
        let records: Vec<_> = replica.records("alert").into_iter().cloned().collect();
        let mut kept = None;
        self.update_if(|s| {
            let mut watches = s.friend_watch.watches.clone();
            for record in &records {
                let at = watches.iter().position(|w| watch_source(w) == record.source);
                if record.deleted {
                    if let Some(at) = at {
                        watches.remove(at);
                    }
                    continue;
                }
                let mut body = record.body.clone();
                body["id"] = json!(0);
                let Ok(mut theirs) = serde_json::from_value::<Watch>(body) else { continue };
                match at {
                    Some(at) => {
                        theirs.id = watches[at].id;
                        watches[at] = theirs;
                    }
                    None => {
                        theirs.id = watches.iter().map(|w| w.id).max().unwrap_or(0) + 1;
                        watches.push(theirs);
                    }
                }
            }
            if watches == s.friend_watch.watches {
                return false;
            }
            s.friend_watch.watches = watches.clone();
            kept = Some(watches);
            true
        });
        if let Some(watches) = kept {
            self.friend_watch_keep(&watches);
        }
    }

    /// Something done here, for the other devices: written now when connected and free, else by whoever holds the replica when
    /// it is done (an event being followed, a press) or at the next connection. Never waits for the replica: what a change from
    /// another device publishes comes back here on the thread that holds it.
    fn devices_note(&self, note: Note) {
        if !self.view().settings.devices.sync {
            return;
        }
        let replica = {
            let mut rt = self.devices.locked();
            rt.notes.push(note);
            rt.replica.clone()
        };
        let Some(shared) = replica else { return };
        let mut replica = match shared.try_lock() {
            Ok(r) => r,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        if replica.ring().is_some() {
            self.devices_flush(&mut replica);
            save_kept(&*replica);
        }
    }

    /// Writes what waited. A note that cannot be written now waits for the next connection.
    fn devices_flush<T: Transport>(&self, replica: &mut Replica<T>) {
        let notes = std::mem::take(&mut self.devices.locked().notes);
        let now = super::unix_ms();
        let mut left = Vec::new();
        for note in notes {
            let written = match &note {
                Note::Dismissed { source } => replica.write("dismissed", source, json!({ "at": now }), false, now).map(|_| ()),
                Note::InviteReceived { invite, account } => {
                    // Received again from VRChat: already in the mailbox (live or hidden), nothing to write.
                    if replica.record("invite", &invite.id).is_some() {
                        Ok(())
                    } else {
                        replica.write_for("invite", &invite.id, json!({ "account": account, "invite": invite }), false, now, Some(INVITE_TTL_DAYS)).map(|_| ())
                    }
                }
                Note::InviteHidden { id, at_vrchat } => {
                    let account = replica.record("invite", id).and_then(|r| r.body["account"].as_str().map(str::to_string));
                    replica.write_for("invite", id, json!({ "at_vrchat": at_vrchat, "account": account }), true, now, Some(INVITE_TTL_DAYS)).map(|_| ())
                }
                Note::Watches(watches) => self.devices_write_watches(replica, watches, now),
            };
            if let Err(e) = written {
                orbiters_core::log_warn!("devices: a change could not be sent to your other devices ({e:#})", e = e); // i18n: not shown (the log)
                left.push(note);
            }
        }
        if !left.is_empty() {
            let mut rt = self.devices.locked();
            left.append(&mut rt.notes);
            rt.notes = left;
        }
    }

    /// The friend alerts as they are here, against what the mailbox holds: what changed or is new is written, what is gone is
    /// a tombstone. What only came from another device is equal and writes nothing.
    fn devices_write_watches<T: Transport>(&self, replica: &mut Replica<T>, watches: &[Watch], now: u64) -> anyhow::Result<()> {
        for w in watches {
            let source = watch_source(w);
            let body = watch_body(w);
            if replica.record("alert", &source).is_some_and(|r| !r.deleted && r.body == body) {
                continue;
            }
            replica.write("alert", &source, body, false, now)?;
        }
        let here: Vec<String> = watches.iter().map(watch_source).collect();
        let gone: Vec<String> = replica.records("alert").into_iter().filter(|r| !r.deleted && !here.contains(&r.source)).map(|r| r.source.clone()).collect();
        for source in gone {
            replica.write("alert", &source, Value::Null, true, now)?;
        }
        Ok(())
    }

    /// At connection: this device's friend alerts and the invites on show, so a device that was off brings them in.
    fn devices_publish_all<T: Transport>(&self, replica: &mut Replica<T>) {
        let s = self.view();
        if let Some(account) = shown_account(&s) {
            for invite in &s.launcher.invites {
                self.devices.locked().notes.push(Note::InviteReceived { invite: invite.clone(), account: account.clone() });
            }
        }
        self.devices.locked().notes.push(Note::Watches(s.friend_watch.watches.clone()));
        self.devices_flush(replica);
    }

    /// The published state changed: invites that arrived here go to the other devices.
    pub(super) fn devices_observe(&self, previous: &Snapshot, published: &Snapshot) {
        if !published.settings.devices.sync || orbiters_core::slice::Slice::same(&previous.launcher, &published.launcher) {
            return;
        }
        let Some(account) = shown_account(published) else { return };
        for invite in &published.launcher.invites {
            if !previous.launcher.invites.iter().any(|i| i.id == invite.id) {
                self.devices_note(Note::InviteReceived { invite: invite.clone(), account: account.clone() });
            }
        }
    }

    /// A boop put away here.
    pub(super) fn devices_dismissed(&self, boop: &str) {
        self.devices_note(Note::Dismissed { source: format!("boop:{boop}") }); // i18n: not shown (a key)
    }

    /// An invite or a request hidden here (and at VRChat when this device had a session for it).
    pub(super) fn devices_invite_hidden(&self, id: &str, at_vrchat: bool) {
        self.devices_note(Note::InviteHidden { id: id.to_string(), at_vrchat });
    }

    /// The friend alerts as kept here now.
    pub(super) fn devices_watches(&self, watches: &[Watch]) {
        self.devices_note(Note::Watches(watches.to_vec()));
    }

    /// A press in Settings, My devices: carried out away from the caller's thread.
    pub fn devices_command(self: &Shared, command: Command) {
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("devices-command".into()) // i18n: not shown (a thread's name)
            .spawn(move || ctl.devices_run(command))
            .or_log("a thread could not be started");
    }

    fn devices_run(&self, command: Command) {
        if command == Command::Retry {
            self.devices.locked().stream += 1;
            self.rests.wake_all();
            return;
        }
        let Some(shared) = self.devices.locked().replica.clone() else { return };
        self.update_if(|s| !std::mem::replace(&mut s.devices.busy, true));
        let done = {
            let mut replica = shared.locked();
            let target = |id: &str| id.parse::<DeviceId>();
            let result = match &command {
                Command::Rename(name) => replica.client.rename(&name_of(name)).map(|_| ()),
                Command::Approve(id) => target(id).and_then(|d| replica.approve(&d)),
                Command::Remove(id) => target(id).and_then(|d| replica.remove(&d)),
                Command::StartOver => replica.start_over(),
                Command::Retry => Ok(()),
            };
            let standing = replica.refresh_key().unwrap_or(Standing::Pending);
            if standing == Standing::Ready {
                self.devices_flush(&mut replica);
            }
            let shown = self.devices_show(&replica, standing);
            save_kept(&*replica);
            result.and(shown)
        };
        self.update_if(|s| std::mem::replace(&mut s.devices.busy, false));
        if let Err(e) = done {
            orbiters_core::log_warn!("devices: {e:#}", e = e); // i18n: not shown (the log)
            self.notify(NoticeKind::Error, tr("Your devices could not be changed. Try again in a moment."));
        }
    }

    /// Ends the devices' thread (the service quits).
    pub(super) fn stop_devices(&self) {
        let mut rt = self.devices.locked();
        rt.stop = true;
        rt.stream += 1;
    }

    /// Tests: a replica of this controller's device on another transport (the fake server), connected.
    #[cfg(test)]
    pub(super) fn devices_attach(&self, replica: Replica<AnyTransport>) -> Shared2 {
        let shared = Arc::new(Mutex::new(replica));
        self.devices.locked().replica = Some(shared.clone());
        shared
    }
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;
