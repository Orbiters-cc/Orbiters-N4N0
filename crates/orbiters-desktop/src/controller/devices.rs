//! My devices (stream F of 2026-11-30, contracts `Docs/n4n0-devices.md`): this app among the member's other Orbiters apps. The
//! service keeps the device key and, per Orbiters account and environment, the sync key ring, its replica and what waits to be
//! sent, in sealed files; it follows the device's event stream from Orbiters, and carries through the encrypted mailbox
//! ([`orbiters_sync`]) what one device did to the others: a dismissed boop, an invite or a request received (shown on every
//! device) and hidden (hidden everywhere, and at VRChat by a device that has a session), and the friend alerts (one list on every
//! device). Off until Settings, My devices, switches it on ([`DevicesSettings::sync`]).
//!
//! What a device writes is only what changed here: what another device wrote is applied, never written back unchanged. What is
//! noted for the other devices belongs to the Orbiters account it was done under, and is sent under that account only.

use super::{Controller, NoticeKind, Shared};
use crate::state::Snapshot;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::launcher::{Invite, Source};
use orbiters_core::locks::*;
use orbiters_i18n::{fill, tr};
use orbiters_n4n0_core::watches::Watch;
use orbiters_sync::api::{Client, Event, Identity, Transport};
use orbiters_sync::replica::{Change, Replica, Saved, Standing};
use orbiters_sync::{DeviceId, DeviceKey, KeyRing};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long an invite stays in the mailbox (VRChat's own expire sooner).
const INVITE_TTL_DAYS: u32 = 3;
const STREAM_IDLE: Duration = Duration::from_secs(70);
const EVENT_MOST: usize = 64 * 1024;
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_MOST: Duration = Duration::from_secs(300);
/// What may wait to be sent, per account (the oldest go first past it).
const OUTBOX_MOST: usize = 500;
/// The most an answer of Orbiters may hold (a mailbox page of 50 items of 16 KB is under it: review B08).
const ANSWER_MOST: u64 = 4 << 20;

pub use crate::devices::{name_of, platform, platform_name, Command, Compared, Reset, Shown, State, Status};

/// Something done here that the other devices should know: kept (sealed, per account) until it is sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Note {
    Dismissed { source: String },
    InviteReceived { invite: Invite, account: String },
    InviteHidden { id: String, at_vrchat: bool },
    /// A friend alert added or changed here (review B10: one operation per alert, never the whole list).
    WatchSet { source: String, body: Value },
    /// A friend alert stopped here.
    WatchGone { source: String },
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
    /// The Orbiters account (environment and member, "production/42") the replica is of.
    account: Option<String>,
    /// What waits to be written, by the account it was done under (review B05).
    notes: Vec<(String, Note)>,
    /// The friend alerts as last sent or applied here (source → body): what a local change is compared with (review B10).
    known_watches: Option<BTreeMap<String, Value>>,
    /// The stream thread's number, and whether it is to stop.
    stream: u64,
    stop: bool,
    /// Pending devices already announced (tray notice), by id.
    announced: Vec<String>,
    /// The reset already told (its time).
    told_reset: Option<String>,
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
        let bytes = response.body_mut().with_config().limit(ANSWER_MOST).read_to_vec()?;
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

/// The kept state of one Orbiters account and environment (review B06: production's and development's never mix).
fn state_file(account: &str) -> Option<PathBuf> {
    let name: String = account.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    file(&format!("devices-state-{name}.bin")) // i18n: not shown (a file name)
}

const KEY_ENTROPY: &[u8] = b"orbiters-device-key"; // i18n: not shown (a seal's label)
const STATE_ENTROPY: &[u8] = b"orbiters-devices-state"; // i18n: not shown (a seal's label)

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    /// The account it is of: a file of another is never taken.
    #[serde(default)]
    account: String,
    ring: Option<String>,
    saved: Saved,
    /// What waited to be sent (review B17).
    #[serde(default)]
    outbox: Vec<Note>,
}

/// This install's device key, made on first use and kept sealed. `None` when it cannot be kept safely (then no device is made: a
/// key that changes at each start would be a new device each time). On Linux the platform's secret store is not used yet: the
/// key would sit in a file anyone who copies the folder opens (review S10), so My devices says it cannot work here.
fn device_key() -> Option<DeviceKey> {
    if cfg!(target_os = "linux") && !cfg!(test) {
        return None;
    }
    let Some(path) = file("device-key.bin") else { return Some(DeviceKey::generate()) }; // i18n: not shown (a file name)
    match orbiters_core::sealed::read::<String>(&path, KEY_ENTROPY) {
        Ok(Some(mut text)) => {
            let bytes = zeroize::Zeroizing::new(orbiters_sync::ids::from_b64u(&text).unwrap_or_default());
            zeroize::Zeroize::zeroize(&mut text);
            let secret = zeroize::Zeroizing::new(<[u8; 32]>::try_from(bytes.as_slice()).ok()?);
            Some(DeviceKey::from_bytes(&secret))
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

fn load_kept(account: &str) -> (Option<KeyRing>, Saved, Vec<Note>) {
    let kept: Kept = state_file(account).and_then(|p| orbiters_core::sealed::read(&p, STATE_ENTROPY).ok().flatten()).filter(|k: &Kept| k.account == account).unwrap_or_default();
    let ring = kept.ring.as_deref().and_then(|r| orbiters_sync::ids::from_b64u(r).ok()).map(zeroize::Zeroizing::new).and_then(|b| KeyRing::import(&b).ok());
    (ring, kept.saved, kept.outbox)
}

fn write_kept(account: &str, kept: &mut Kept) {
    if let Some(path) = state_file(account) {
        orbiters_core::sealed::write(&path, kept, STATE_ENTROPY).or_log("the devices' state could not be kept");
    }
    if let Some(ring) = kept.ring.as_mut() {
        zeroize::Zeroize::zeroize(ring);
    }
}

/// The watch's key on every device (its local number differs from device to device).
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

fn watch_map(watches: &[Watch]) -> BTreeMap<String, Value> {
    watches.iter().map(|w| (watch_source(w), watch_body(w))).collect()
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

    /// The account changes are noted under now: the environment and the member ("production/42"); none while nobody is known.
    fn devices_account(&self) -> Option<String> {
        self.view().account.member.clone()
    }

    /// The kept state of the live replica (ring, replica, what waits for its account).
    fn devices_save<T: Transport>(&self, replica: &Replica<T>) {
        let Some(account) = self.devices.locked().account.clone() else { return };
        let outbox = self.devices.locked().notes.iter().filter(|(a, _)| *a == account).map(|(_, n)| n.clone()).collect();
        let mut kept = Kept { account: account.clone(), ring: replica.ring().map(|r| orbiters_sync::ids::b64u(&r.export())), saved: replica.saved().clone(), outbox };
        write_kept(&account, &mut kept);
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
        let (Some((api, token)), Some(account)) = (self.account_api().filter(|_| self.identity_epoch() == epoch), snap.account.member.clone()) else {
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
        let scope = if snap.account.development { "development" } else { "production" }; // i18n: not shown (an environment's key)
        let (ring, saved, outbox) = load_kept(&account);
        {
            // What waited from an earlier run of this account comes back first, before anything noted since.
            let mut rt = self.devices.locked();
            let since: Vec<(String, Note)> = std::mem::take(&mut rt.notes);
            rt.notes = outbox.into_iter().map(|n| (account.clone(), n)).chain(since).collect();
        }
        let replica = Replica::new(Client::new(AnyTransport(Box::new(https(&api, &token))), key, identity), scope, ring, saved);
        let shared = Arc::new(Mutex::new(replica));
        let number = {
            let mut rt = self.devices.locked();
            rt.replica = Some(shared.clone());
            rt.account = Some(account.clone());
            rt.known_watches = None;
            rt.stream += 1;
            rt.stream
        };
        let standing = shared.locked().connect().map_err(|e| {
            self.devices_drop(State::Unavailable(tr("Orbiters can't be reached for your devices right now.").to_string()));
            e
        })?;
        let session = shared.locked().session().unwrap_or_default();
        // The stream first, then the reading of everything (review B09): nothing that changes between the two is missed. An event
        // that cannot be followed ends the stream, and the next one reads everything again.
        let url = format!("{}/events", api.url("n4n0/devices")); // i18n: not shown (a path)
        let mut reconciled = false;
        let mut failed = false;
        let still = || {
            let current = {
                let rt = self.devices.locked();
                !rt.stop && rt.stream == number
            } && self.view().settings.devices.sync
                && self.identity_epoch() == epoch;
            if current && !reconciled {
                reconciled = true;
                if let Err(e) = self.devices_ready(&shared, standing) {
                    orbiters_core::log_warn!("devices: {e:#}", e = e); // i18n: not shown (the log)
                    failed = true;
                    return false;
                }
            }
            current
        };
        let headers = [("X-Orbiters-Device-Session", session.as_str())]; // i18n: not shown (a header)
        let followed = super::event_stream::follow_with(&url, &token, &headers, STREAM_IDLE, EVENT_MOST, still, |name, data| self.devices_event(&shared, Event::parse(name, data)));
        followed?;
        anyhow::ensure!(!failed, "the devices could not be read after the stream opened"); // i18n: not shown (the log)
        let wanted = {
            let rt = self.devices.locked();
            !rt.stop && rt.stream == number
        } && self.view().settings.devices.sync;
        // Ended by Orbiters (a restart, a proxy, a quiet hour, an event not followed) while still wanted: opened again soon.
        Ok(wanted.then_some(RETRY_FIRST))
    }

    /// No replica any more (off, signed out, unreachable): what is shown says why. What waited stays in its account's file.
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

    /// Connected: the key fetched (or the comparisons shown while pending), the mailbox caught up, what waited written.
    fn devices_ready(&self, shared: &Shared2, standing: Standing) -> anyhow::Result<()> {
        let mut replica = shared.locked();
        let standing = if standing == Standing::Ready { replica.refresh_key()? } else { standing };
        if replica.ready() {
            let changes = replica.catch_up(super::unix_ms())?;
            self.devices_apply(&replica, &changes);
            self.devices_publish_all(&mut replica);
        }
        self.devices_show(&mut replica, standing)?;
        self.devices_save(&*replica);
        Ok(())
    }

    /// The devices list as Orbiters has it, this device's place in it, and the comparisons of codes (moved on a step each).
    fn devices_show<T: Transport>(&self, replica: &mut Replica<T>, standing: Standing) -> anyhow::Result<()> {
        let listed = replica.devices()?;
        let views = replica.comparisons()?;
        let me = replica.id();
        let this = listed.devices.iter().find(|d| d.device_id == me);
        let name_of_id = |id: &DeviceId| listed.devices.iter().find(|d| &d.device_id == id).map(|d| d.name.clone()).unwrap_or_default();
        let devices: Vec<Shown> = listed
            .devices
            .iter()
            .filter(|d| d.device_id != me)
            .map(|d| {
                let view = views.iter().find(|v| v.pending == d.device_id && v.approver == me);
                Shown {
                    id: d.device_id.to_string(),
                    name: d.name.clone(),
                    platform: d.platform.clone(),
                    last_seen: d.last_seen_at.clone(),
                    pending: !d.approved(),
                    code: view.and_then(|v| v.code.clone()),
                    comparing: view.is_some_and(|v| v.code.is_none()),
                }
            })
            .collect();
        let pending = standing == Standing::Pending || !replica.ready();
        let mine: Vec<_> = views.iter().filter(|v| v.pending == me && pending).collect();
        let codes = mine
            .iter()
            .filter_map(|v| Some(Compared { id: v.approver.to_string(), name: name_of_id(&v.approver), code: v.code.clone()?, confirmed: replica.saved().pinned.contains(&v.approver) }))
            .collect();
        let comparing_with = mine.iter().filter(|v| v.code.is_none() && !v.broken).map(|v| name_of_id(&v.approver)).collect();
        let broken_with = mine.iter().filter(|v| v.broken).map(|v| name_of_id(&v.approver)).collect();
        // Made pending by another device's "Start over": said by its own record (also when this device was away then).
        let reset = this.filter(|d| !d.approved()).and_then(|d| {
            let by = d.reset_by.as_ref()?;
            let who = listed.devices.iter().find(|x| &x.device_id == by);
            Some(Reset { name: who.map(|x| x.name.clone()).unwrap_or_else(|| tr("A device since removed").to_string()), platform: who.map(|x| x.platform.clone()).unwrap_or_default(), at: d.reset_at.clone().unwrap_or_default() })
        });
        let status = Status {
            state: if pending { State::Pending } else { State::Ready },
            this_id: me.to_string(),
            this_name: this.map(|d| d.name.clone()).unwrap_or_default(),
            devices,
            codes,
            comparing_with,
            broken_with,
            reset: reset.clone(),
            busy: false,
        };
        self.devices_announce(&status);
        if let Some(reset) = reset {
            self.devices_told_reset(&reset);
        }
        self.update_if(|s| {
            let changed = s.devices != status;
            s.devices = status;
            changed
        });
        Ok(())
    }

    /// Another device started over (whoever holds the Orbiters sign-in can): said loudly, once per reset, in the window and by the
    /// system's notification (the tray), naming the device. Nothing is shared with it until this device is added again from it,
    /// after comparing codes.
    fn devices_told_reset(&self, reset: &Reset) {
        {
            let mut rt = self.devices.locked();
            if rt.told_reset.as_deref() == Some(reset.at.as_str()) {
                return;
            }
            rt.told_reset = Some(reset.at.clone());
        }
        let text = fill(&tr("Your devices were reset by {name} ({platform}): this device no longer shares anything with your others until you add it again from there, after comparing codes. If that was not you, change your Orbiters password."), &[("name", &reset.name), ("platform", &platform_name(&reset.platform))]);
        let title = tr("Your devices were reset");
        if crate::system_notice::here() {
            crate::system_notice::show(title, &text).map_err(|e| orbiters_core::log_warn!("devices: the notification was not shown ({e})", e = e)).ok(); // i18n: not shown (the log)
        }
        // In the window too, whatever the system showed: on every device, loudly.
        self.notify(NoticeKind::Warning, text);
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
            let text = fill(&tr("{name} ({platform}) asks to join your devices. Compare its code in Settings, My devices, before adding it."), &[("name", &d.name), ("platform", &platform_name(&d.platform))]);
            let shown = crate::system_notice::here() && crate::system_notice::show(&tr("A new device asks to join"), &text).map_err(|e| orbiters_core::log_warn!("devices: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
            if !shown {
                self.notify(NoticeKind::Info, text);
            }
        }
    }

    /// One event of the device's stream. False when it could not be followed: the stream ends, and the next one reads
    /// everything again (review B09).
    fn devices_event(&self, shared: &Shared2, event: Event) -> bool {
        // An event of an account that is no longer the one signed in is not applied (review B05; the stream ends at its next line).
        if self.devices.locked().account != self.devices_account() {
            return false;
        }
        let mut replica = shared.locked();
        let done = match event {
            Event::MailboxChanged { .. } if replica.ready() => replica.catch_up(super::unix_ms()).map(|changes| self.devices_apply(&replica, &changes)),
            Event::MailboxChanged { .. } => Ok(()),
            Event::DevicesReset { name, platform, at, .. } => {
                self.devices_told_reset(&Reset { name, platform, at });
                replica.refresh_key().and_then(|standing| self.devices_show(&mut replica, standing))
            }
            Event::PairingChanged => replica.refresh_key().and_then(|standing| self.devices_show(&mut replica, standing)),
            Event::DevicesChanged | Event::KeyChanged { .. } => replica.refresh_key().and_then(|standing| {
                if replica.ready() {
                    let changes = replica.catch_up(super::unix_ms())?;
                    self.devices_apply(&replica, &changes);
                }
                self.devices_show(&mut replica, standing)
            }),
            Event::Removed => {
                // Removed: the keys and what was read with them go from this computer too (review S07), at once.
                drop(replica);
                if let Some(account) = self.devices.locked().account.clone() {
                    if let Some(path) = state_file(&account) {
                        orbiters_core::sealed::remove(&path).or_log("the devices' state could not be removed");
                    }
                    self.devices.locked().notes.retain(|(a, _)| *a != account);
                }
                self.devices_drop(State::Unavailable(tr("This device was removed from your devices. Turn My devices off and on to ask to join again.").to_string()));
                return false;
            }
            // Direct messages have no use yet (stream L and later ones); unknown events are ignored.
            Event::Message(_) | Event::Other => Ok(()),
        };
        let followed = match done {
            Ok(()) => true,
            Err(e) => {
                orbiters_core::log_warn!("devices: an event could not be followed ({e:#})", e = e); // i18n: not shown (the log)
                false
            }
        };
        // What was noted meanwhile (while this thread held the replica).
        if replica.ready() {
            self.devices_flush(&mut replica);
        }
        self.devices_save(&*replica);
        followed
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

    /// The invites other devices received for the account on show here, in its list; the hidden and expired ones out of it.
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
        // Only what changed: an alert this device has and the others never heard of stays (review B10).
        let changed: Vec<_> = changes.iter().filter(|c| c.kind == "alert").filter_map(|c| c.record.clone()).collect();
        let mut kept = None;
        self.update_if(|s| {
            let mut watches = s.friend_watch.watches.clone();
            for record in &changed {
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
        let now = self.view().friend_watch.watches.clone();
        {
            let mut rt = self.devices.locked();
            if let Some(known) = rt.known_watches.as_mut() {
                for record in &changed {
                    if record.deleted {
                        known.remove(&record.source);
                    }
                }
                for (source, body) in watch_map(&now) {
                    known.insert(source, body);
                }
            }
        }
        let _ = replica;
        if let Some(watches) = kept {
            self.friend_watch_keep(&watches);
        }
    }

    /// Something done here, for the other devices, under the Orbiters account signed in now: kept at once with that account's
    /// state, written when connected and free, else by whoever holds the replica when it is done, or at the next connection of
    /// that account. Never waits for the replica: what a change from another device publishes comes back here on the thread that
    /// holds it.
    fn devices_note(&self, note: Note) {
        if !self.view().settings.devices.sync {
            return;
        }
        let Some(account) = self.devices_account() else { return };
        let (replica, live_account) = {
            let mut rt = self.devices.locked();
            rt.notes.push((account.clone(), note));
            let of_account: Vec<usize> = rt.notes.iter().enumerate().filter(|(_, (a, _))| *a == account).map(|(i, _)| i).collect();
            if of_account.len() > OUTBOX_MOST {
                let oldest = of_account[0];
                rt.notes.remove(oldest);
            }
            (rt.replica.clone(), rt.account.clone())
        };
        if live_account.as_deref() != Some(account.as_str()) {
            // No replica of that account now: kept in its file, sent at its next connection.
            let (ring, saved, _) = load_kept(&account);
            let outbox = self.devices.locked().notes.iter().filter(|(a, _)| *a == account).map(|(_, n)| n.clone()).collect();
            let mut kept = Kept { account: account.clone(), ring: ring.map(|r| orbiters_sync::ids::b64u(&r.export())), saved, outbox };
            write_kept(&account, &mut kept);
            return;
        }
        let Some(shared) = replica else { return };
        let mut replica = match shared.try_lock() {
            Ok(r) => r,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        if replica.ready() {
            self.devices_flush(&mut replica);
        }
        self.devices_save(&*replica);
    }

    /// Writes what waited for the live replica's account. A note that cannot be written now waits for the next connection; the
    /// notes of another account are never sent here (review B05).
    fn devices_flush<T: Transport>(&self, replica: &mut Replica<T>) {
        let (notes, account) = {
            let mut rt = self.devices.locked();
            let Some(account) = rt.account.clone() else { return };
            let (mine, others): (Vec<_>, Vec<_>) = std::mem::take(&mut rt.notes).into_iter().partition(|(a, _)| *a == account);
            rt.notes = others;
            (mine, account)
        };
        let now = super::unix_ms();
        let mut left = Vec::new();
        for (whose, note) in notes {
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
                Note::WatchSet { source, body } => {
                    if replica.record("alert", source).is_some_and(|r| !r.deleted && r.body == *body) {
                        Ok(())
                    } else {
                        replica.write("alert", source, body.clone(), false, now).map(|_| ())
                    }
                }
                Note::WatchGone { source } => {
                    if replica.record("alert", source).is_some_and(|r| !r.deleted) {
                        replica.write("alert", source, Value::Null, true, now).map(|_| ())
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(e) = written {
                orbiters_core::log_warn!("devices: a change could not be sent to your other devices ({e:#})", e = e); // i18n: not shown (the log)
                left.push((whose, note));
            }
        }
        let _ = account;
        if !left.is_empty() {
            let mut rt = self.devices.locked();
            left.append(&mut rt.notes);
            rt.notes = left;
        }
    }

    /// At connection: the invites on show and the friend alerts this device has that the mailbox does not (never a deletion: an
    /// alert this device misses may be another's new one).
    fn devices_publish_all<T: Transport>(&self, replica: &mut Replica<T>) {
        let s = self.view();
        let Some(account) = self.devices.locked().account.clone() else { return };
        let mut notes = Vec::new();
        if let Some(vrchat) = shown_account(&s) {
            for invite in &s.launcher.invites {
                notes.push((account.clone(), Note::InviteReceived { invite: invite.clone(), account: vrchat.clone() }));
            }
        }
        let current = watch_map(&s.friend_watch.watches);
        for (source, body) in &current {
            notes.push((account.clone(), Note::WatchSet { source: source.clone(), body: body.clone() }));
        }
        {
            let mut rt = self.devices.locked();
            rt.known_watches = Some(current);
            rt.notes.extend(notes);
        }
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

    /// The friend alerts as kept here now: what changed since they were last sent or applied, alert by alert (review B10).
    pub(super) fn devices_watches(&self, watches: &[Watch]) {
        let current = watch_map(watches);
        let known = std::mem::replace(&mut self.devices.locked().known_watches, Some(current.clone()));
        let Some(known) = known else {
            // Not connected since this run started: every alert here is said (a set: nothing is removed elsewhere by it).
            for (source, body) in current {
                self.devices_note(Note::WatchSet { source, body });
            }
            return;
        };
        for (source, body) in &current {
            if known.get(source) != Some(body) {
                self.devices_note(Note::WatchSet { source: source.clone(), body: body.clone() });
            }
        }
        for source in known.keys().filter(|s| !current.contains_key(*s)) {
            self.devices_note(Note::WatchGone { source: source.clone() });
        }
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
                Command::Compare(id) => target(id).and_then(|d| replica.compare_with(&d)),
                Command::Confirm(id) => target(id).and_then(|d| replica.confirm(&d)),
                Command::Approve(id) => target(id).and_then(|d| replica.approve(&d)),
                Command::Remove(id) => target(id).and_then(|d| replica.remove(&d)),
                Command::StartOver => replica.start_over(),
                Command::Retry => Ok(()),
            };
            let standing = replica.refresh_key().unwrap_or(Standing::Pending);
            if replica.ready() {
                self.devices_flush(&mut replica);
            }
            let shown = self.devices_show(&mut replica, standing);
            self.devices_save(&*replica);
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

    /// Tests: a replica of this controller's device on another transport (the fake server), for the account signed in now.
    #[cfg(test)]
    pub(super) fn devices_attach(&self, replica: Replica<AnyTransport>) -> Shared2 {
        let shared = Arc::new(Mutex::new(replica));
        let mut rt = self.devices.locked();
        rt.replica = Some(shared.clone());
        rt.account = self.view().account.member.clone();
        shared
    }
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;
