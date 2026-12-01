//! Leases (DESIGN-V2 A37, stream S's request), model-tested: two and three devices of one member contend for one lease —
//! claim, renew, give up — through calls that never arrive, answers lost after the server took them, fail-stop crashes
//! (restarted from what the journal kept), reconnects and the server's time jumping past lives. Checked on the server's whole
//! history after every step:
//! (L1) a version naming a holder was written over nothing, a goodbye, the same holder's version, or a lapsed one (by the
//!      server's time when it was taken): a claim never lands over a live holder;
//! (L2) a goodbye was written over its writer's own version: a former holder never evicts the current one;
//! and after every schedule, with the faults off and everyone reading again: (L3) at most one device believes it holds the
//! lease, and every device sees the same holder.
//!
//! `LEASE_RUNS` (default 3000) and `LEASE_STEPS` (default 40); `LEASE_SEED` selects one.

use orbiters_sync::engine::{Engine, Role, State};
use orbiters_sync::keys::DeviceKey;
use orbiters_sync::lease::{self, Outcome};
use orbiters_sync::log::{Chain, Ctx, Entry};
use orbiters_sync::mem::{Conn, MemServer};
use orbiters_sync::merge::Record;
use orbiters_sync::pairing::Session;
use orbiters_sync::server::{Fail, GrantOp, LogView, Page, Put, Server, Step};
use orbiters_sync::wire::{Envelope, Item, Verdict};
use std::sync::{Arc, Mutex};

const KIND: &str = "vrchost";
const SOURCE: &str = "vrchat:usr_test";
const TTL: u64 = 5 * 60 * 1000;

#[derive(Clone)]
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
    fn chance(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
}

fn ctx() -> Ctx {
    Ctx { env: "production".into(), member: 1 }
}

/// Faults of one device: calls that never arrive, answers lost after the server took them, fail-stop crashes.
struct Faults {
    on: bool,
    crashed: bool,
    rng: Rng,
}

struct Faulty {
    inner: Conn,
    f: Arc<Mutex<Faults>>,
}

impl Faulty {
    fn before(&self) -> Result<(), Fail> {
        let mut f = self.f.lock().unwrap();
        if f.crashed {
            return Err(Fail::Stopped);
        }
        if f.on && f.rng.chance(4) {
            return Err(Fail::Unreachable);
        }
        if f.on && f.rng.chance(2) {
            f.crashed = true;
            return Err(Fail::Stopped);
        }
        Ok(())
    }
    fn after<T>(&self, r: Result<T, Fail>) -> Result<T, Fail> {
        let mut f = self.f.lock().unwrap();
        if f.on && f.rng.chance(5) {
            return Err(Fail::Unreachable);
        }
        if f.on && f.rng.chance(2) {
            f.crashed = true;
            return Err(Fail::Stopped);
        }
        r
    }
}

macro_rules! through {
    ($s:ident, $call:expr) => {{
        $s.before()?;
        let r = $call;
        $s.after(r)
    }};
}

impl Server for Faulty {
    fn log(&mut self, a: Option<u64>, m: u64) -> Result<LogView, Fail> {
        through!(self, self.inner.log(a, m))
    }
    fn append(&mut self, e: &[Entry], v: &[Envelope], p: Option<&[u8; 16]>) -> Result<(), Fail> {
        through!(self, self.inner.append(e, v, p))
    }
    fn genesis(&mut self, e: &Entry, v: &Envelope, op: GrantOp, c: &str) -> Result<(), Fail> {
        through!(self, self.inner.genesis(e, v, op, c))
    }
    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail> {
        through!(self, self.inner.request_code(op))
    }
    fn answer_reset(&mut self, a: bool, g: &[u8; 32], s: &[u8; 64]) -> Result<(), Fail> {
        through!(self, self.inner.answer_reset(a, g, s))
    }
    fn envelopes(&mut self) -> Result<Vec<Envelope>, Fail> {
        through!(self, self.inner.envelopes())
    }
    fn items(&mut self, after: u64) -> Result<Page, Fail> {
        through!(self, self.inner.items(after))
    }
    fn put(&mut self, e: u64, i: &Item, op: &str, seq: u64) -> Result<Put, Fail> {
        through!(self, self.inner.put(e, i, op, seq))
    }
    fn pairing_open(&mut self, n: &str, p: &str) -> Result<Session, Fail> {
        through!(self, self.inner.pairing_open(n, p))
    }
    fn pairings(&mut self) -> Result<Vec<Session>, Fail> {
        through!(self, self.inner.pairings())
    }
    fn pairing_step(&mut self, sid: &[u8; 16], step: Step) -> Result<(), Fail> {
        through!(self, self.inner.pairing_step(sid, step))
    }
}

struct Device {
    key: [u8; 32],
    engine: Engine,
    disk: Arc<Mutex<State>>,
    f: Arc<Mutex<Faults>>,
}

impl Device {
    fn new(seed: u64) -> Self {
        let key = *DeviceKey::generate().to_bytes();
        let disk = Arc::new(Mutex::new(State::default()));
        let f = Arc::new(Mutex::new(Faults { on: false, crashed: false, rng: Rng(seed) }));
        let mut d = Device { key, engine: Engine::new(ctx(), DeviceKey::from_bytes(&key), State::default()), disk, f };
        d.journal();
        d
    }
    fn journal(&mut self) {
        let (disk, f) = (self.disk.clone(), self.f.clone());
        self.engine.set_journal(move |st: &State| {
            if f.lock().unwrap().crashed {
                return Err(Fail::Stopped);
            }
            *disk.lock().unwrap() = st.clone();
            Ok(())
        });
    }
    /// Starts again from what the journal kept.
    fn restart(&mut self) {
        let st = self.disk.lock().unwrap().clone();
        self.engine = Engine::new(ctx(), DeviceKey::from_bytes(&self.key), st);
        self.journal();
        self.f.lock().unwrap().crashed = false;
    }
    fn conn(&self, srv: &MemServer) -> Faulty {
        Faulty { inner: srv.conn(&ctx(), self.engine.id()), f: self.f.clone() }
    }
}

/// A first device and the others paired to it, with no faults.
fn members(srv: &MemServer, n: usize, seed: u64) -> Vec<Device> {
    let now = srv.0.lock().unwrap().now;
    let mut devices: Vec<Device> = (0..n).map(|i| Device::new(seed.wrapping_mul(31).wrapping_add(i as u64))).collect();
    let mut c = devices[0].conn(srv);
    devices[0].engine.request_code(&mut c, GrantOp::Genesis).unwrap();
    let code = srv.code(&ctx(), GrantOp::Genesis, &devices[0].engine.id()).unwrap();
    devices[0].engine.genesis(&mut c, GrantOp::Genesis, &code, now).unwrap();
    for i in 1..n {
        let (a, rest) = devices.split_at_mut(i);
        let (a, d) = (&mut a[0], &mut rest[0]);
        let (mut ca, mut cn) = (a.conn(srv), d.conn(srv));
        d.engine.pair_open(&mut cn, "PC", "windows", now).unwrap();
        let sid = d.engine.st.pairings.iter().find(|p| p.role == Role::New).unwrap().sid;
        a.engine.sync(&mut ca, now).unwrap();
        a.engine.pair_compare(&mut ca, &sid, now).unwrap();
        for _ in 0..3 {
            d.engine.pair_advance(&mut cn, now).unwrap();
            a.engine.pair_advance(&mut ca, now).unwrap();
        }
        let code = d.engine.st.pairings.iter().find(|p| p.sid == sid).unwrap().code().unwrap();
        d.engine.pair_same_code(&mut cn, &sid, &code).unwrap();
        a.engine.pair_add(&mut ca, &sid, &code, now).unwrap();
        d.engine.sync(&mut cn, now).unwrap();
        assert!(d.engine.ready());
    }
    for d in devices.iter_mut() {
        let mut c = d.conn(srv);
        d.engine.sync(&mut c, now).unwrap();
    }
    devices
}

/// The lease versions the server took, in order: (holder or goodbye writer, goodbye?, expires_at, taken at).
fn history(srv: &MemServer, reader: &Engine) -> Vec<(orbiters_sync::DeviceId, bool, Option<orbiters_sync::DeviceId>, u64, u64)> {
    let chain: &Chain = reader.st.chain.as_ref().unwrap();
    let s = srv.0.lock().unwrap();
    let mut out = Vec::new();
    for ((_, _, _, item, _), at) in s.accepted.iter().zip(s.accepted_at.iter()) {
        if item.header.kind != KIND {
            continue;
        }
        let Verdict::Valid(Some(plain)) = item.judge(chain, reader.ring()) else { continue };
        let Ok(r) = serde_json::from_slice::<Record>(&plain) else { continue };
        let holder = r.body["holder"].as_str().and_then(|h| h.parse().ok());
        out.push((item.header.writer, r.deleted, holder, item.header.expires_at, *at));
    }
    out
}

fn check(srv: &MemServer, reader: &Engine) -> Result<(), String> {
    let h = history(srv, reader);
    for i in 0..h.len() {
        let (writer, goodbye, holder, _, at) = h[i];
        let prev = i.checked_sub(1).map(|j| h[j]);
        if goodbye {
            // (L2) a goodbye only over its writer's own live version.
            if !prev.is_some_and(|p| !p.1 && p.2 == Some(writer)) {
                return Err(format!("(L2) version {i}: a goodbye by {writer} over {prev:?}"));
            }
        } else {
            if holder != Some(writer) {
                return Err(format!("(L1) version {i}: written by {writer} naming {holder:?}"));
            }
            // (L1) a claim only over nothing, a goodbye, its own version, or a lapsed one.
            let ok = match prev {
                None => true,
                Some((_, true, ..)) => true,
                Some((_, false, Some(p), _, _)) if p == writer => true,
                Some((_, false, _, expires, _)) => expires <= at,
            };
            if !ok {
                return Err(format!("(L1) version {i}: {writer} claimed over a live holder: {prev:?}, taken at {at}"));
            }
        }
    }
    Ok(())
}

fn run(seed: u64, steps: usize, n: usize) -> Result<(usize, usize), String> {
    orbiters_sync::keys::seed_for_tests(Some(seed.wrapping_mul(0x2545_F491_4F6C_DD1D)));
    let srv = MemServer::default();
    let mut now = 1_000_000_000u64;
    srv.set_now(now);
    let mut devices = members(&srv, n, seed);
    let mut rng = Rng(seed ^ 0x1EA5E);
    let faults = seed % 4 != 0;
    let mut crashes = 0;
    for step in 0..steps {
        now += 1 + rng.below(90_000);
        if rng.chance(8) {
            now += TTL + rng.below(TTL);
        }
        srv.set_now(now);
        let d = rng.below(n as u64) as usize;
        let dev = &mut devices[d];
        dev.f.lock().unwrap().on = faults;
        let mut c = dev.conn(&srv);
        let _ = match rng.below(6) {
            0 | 1 => lease::claim(&mut dev.engine, &mut c, KIND, SOURCE, TTL, now).map(|_| ()),
            2 => lease::renew(&mut dev.engine, &mut c, KIND, SOURCE, TTL, now).map(|_| ()),
            3 => lease::release(&mut dev.engine, &mut c, KIND, SOURCE, TTL, now).map(|_| ()),
            4 => {
                dev.engine.resync();
                dev.engine.sync(&mut c, now).map(|_| ())
            }
            _ => {
                dev.restart();
                Ok(())
            }
        };
        if dev.f.lock().unwrap().crashed {
            crashes += 1;
            dev.restart();
        }
        check(&srv, &devices[0].engine).map_err(|e| format!("step {step}: {e}"))?;
    }
    // (L3) faults off, everyone reads again (twice): one holder at most, the same for all.
    for _ in 0..2 {
        for dev in devices.iter_mut() {
            dev.f.lock().unwrap().on = false;
            let mut c = dev.conn(&srv);
            dev.engine.resync();
            dev.engine.sync(&mut c, now).map_err(|e| format!("converge: {e:?}"))?;
        }
    }
    let views: Vec<_> = devices.iter().map(|d| lease::observe(&d.engine, KIND, SOURCE, now)).collect();
    let mine = views.iter().filter(|v| v.mine).count();
    if mine > 1 || views.windows(2).any(|w| w[0].holder != w[1].holder) {
        return Err(format!("(L3) after convergence: {views:?}"));
    }
    // Then everyone tries to claim, in turn, faults off: exactly one ends holding it.
    for dev in devices.iter_mut() {
        let mut c = dev.conn(&srv);
        let _ = lease::claim(&mut dev.engine, &mut c, KIND, SOURCE, TTL, now);
    }
    for dev in devices.iter_mut() {
        let mut c = dev.conn(&srv);
        dev.engine.sync(&mut c, now).map_err(|e| format!("converge: {e:?}"))?;
    }
    let holders = devices.iter().filter(|d| lease::observe(&d.engine, KIND, SOURCE, now).mine).count();
    if holders != 1 {
        return Err(format!("(L3) after everyone claimed: {holders} holders"));
    }
    check(&srv, &devices[0].engine)?;
    Ok((history(&srv, &devices[0].engine).len(), crashes))
}

#[test]
fn a_lease_never_has_two_holders_and_a_goodbye_never_evicts_the_current_one() {
    let runs: u64 = std::env::var("LEASE_RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    let steps: usize = std::env::var("LEASE_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let seeds: Vec<u64> = match std::env::var("LEASE_SEED").ok().and_then(|v| v.parse().ok()) {
        Some(s) => vec![s],
        None => (1..=runs).collect(),
    };
    let (mut versions, mut crashes) = (0, 0);
    for seed in &seeds {
        let n = 2 + (*seed % 2) as usize;
        match run(*seed, steps, n) {
            Ok((v, c)) => {
                versions += v;
                crashes += c;
            }
            Err(e) => panic!("seed {seed} ({n} devices) broke a lease invariant: {e}"),
        }
    }
    println!("lease: {} runs (2 and 3 devices), {} steps each; lease versions taken {versions}; crashes {crashes}", seeds.len(), steps);
    assert!(versions > seeds.len(), "the schedules do not exercise the lease");
}

#[test]
fn a_stale_goodbye_retried_after_a_conflict_never_evicts_the_new_holder() {
    let srv = MemServer::default();
    let mut now = 1_000_000_000u64;
    srv.set_now(now);
    let mut d = members(&srv, 2, 7);
    let (a, b) = d.split_at_mut(1);
    let (a, b) = (&mut a[0], &mut b[0]);
    assert!(matches!({ let mut c = a.conn(&srv); lease::claim(&mut a.engine, &mut c, KIND, SOURCE, TTL, now) }.unwrap(), Outcome::Done(_)));
    assert!(matches!({ let mut c = b.conn(&srv); lease::claim(&mut b.engine, &mut c, KIND, SOURCE, TTL, now) }.unwrap(), Outcome::Held(_)));
    // a's life ends (a was away); b takes it over; a comes back and says goodbye: nothing written.
    now += TTL + 60_000;
    srv.set_now(now);
    assert!(matches!({ let mut c = b.conn(&srv); lease::claim(&mut b.engine, &mut c, KIND, SOURCE, TTL, now) }.unwrap(), Outcome::Done(_)));
    let before = srv.0.lock().unwrap().accepted.len();
    assert!(matches!({ let mut c = a.conn(&srv); lease::release(&mut a.engine, &mut c, KIND, SOURCE, TTL, now) }.unwrap(), Outcome::Held(_)));
    assert!(matches!({ let mut c = a.conn(&srv); lease::renew(&mut a.engine, &mut c, KIND, SOURCE, TTL, now) }.unwrap(), Outcome::Held(_)));
    assert_eq!(srv.0.lock().unwrap().accepted.len(), before, "nothing written by the former holder");
    assert!(lease::observe(&b.engine, KIND, SOURCE, now).mine);
}

/// The compare-and-set itself: a write conditioned on a version that is no longer the stored one (a device that did not read
/// again) is refused by the server and nothing is written; the device then holds what is stored.
#[test]
fn a_lease_write_on_a_stale_view_is_lost_never_written() {
    let srv = MemServer::default();
    let now = 1_000_000_000u64;
    srv.set_now(now);
    let mut d = members(&srv, 2, 11);
    let (a, b) = d.split_at_mut(1);
    let (a, b) = (&mut a[0], &mut b[0]);
    let stale = lease::observe(&b.engine, KIND, SOURCE, now).version;
    assert!(matches!({ let mut c = a.conn(&srv); lease::claim(&mut a.engine, &mut c, KIND, SOURCE, TTL, now) }.unwrap(), Outcome::Done(_)));
    let before = srv.0.lock().unwrap().accepted.len();
    let body = serde_json::json!({ "holder": b.engine.id().to_string() });
    let written = { let mut c = b.conn(&srv); b.engine.put_if(&mut c, KIND, SOURCE, body, false, TTL, stale, now) }.unwrap();
    assert!(!written, "lost");
    assert_eq!(srv.0.lock().unwrap().accepted.len(), before, "nothing written");
    assert_eq!(lease::observe(&b.engine, KIND, SOURCE, now).holder, Some(a.engine.id()), "what is stored is now known");
    // This device has now read the newer version; a caller still conditioning on the older one (its own stale view) is
    // refused here too — the engine never swaps in the version it happens to hold.
    let body = serde_json::json!({ "holder": b.engine.id().to_string() });
    let written = { let mut c = b.conn(&srv); b.engine.put_if(&mut c, KIND, SOURCE, body, false, TTL, stale, now) }.unwrap();
    assert!(!written, "lost: the version given is not the one read");
    assert_eq!(srv.0.lock().unwrap().accepted.len(), before, "nothing written");
    assert_eq!(lease::observe(&a.engine, KIND, SOURCE, now).holder, Some(a.engine.id()));
}
