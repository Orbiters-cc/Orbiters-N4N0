//! Two phones and a computer's stand-in against the in-memory reference server (`orbiters_sync::mem`): the real engine,
//! the real sealed files (a memory key holder), no network. The devices join each other as the apps do: by themselves.

use super::*;
use orbiters_core::keystore::{Keyed, MemoryHolder};
use orbiters_sync::mem::{Conn, MemServer};

impl Link for Conn {
    fn capable(&mut self) -> Result<bool, Fail> {
        Ok(true)
    }
    fn session(&self) -> Option<String> {
        None
    }
}

struct Fake {
    srv: MemServer,
    offered: AtomicBool,
    reachable: AtomicBool,
}

impl Connector for Fake {
    fn capable(&self, _: &Identity) -> Result<bool, Fail> {
        if !self.reachable.load(Ordering::SeqCst) {
            return Err(Fail::Unreachable);
        }
        Ok(self.offered.load(Ordering::SeqCst))
    }
    fn link(&self, id: &Identity, key: &DeviceKey, _: &str) -> Box<dyn Link> {
        Box::new(self.srv.conn(&Ctx { env: id.env.clone(), member: id.member }, key.id()))
    }
    fn follow(&self, _: &Identity, _: &str, _: &dyn Fn() -> bool, _: &dyn Fn()) -> anyhow::Result<()> {
        Ok(())
    }
}

struct Phone {
    dir: PathBuf,
    name: &'static str,
    store: Arc<dyn KeyStore>,
    notices: Mutex<Vec<Notice>>,
    withdrawn: Mutex<Vec<String>>,
    locked: AtomicBool,
}

impl Host for Phone {
    fn store(&self) -> Result<Arc<dyn KeyStore>, String> {
        if self.locked.load(Ordering::SeqCst) {
            return Err("The phone's key store is locked.".into());
        }
        Ok(self.store.clone())
    }
    fn dir(&self) -> PathBuf {
        self.dir.clone()
    }
    fn phone_name(&self) -> String {
        self.name.into()
    }
    fn platform(&self) -> &'static str {
        "ios"
    }
    fn changed(&self) {}
    fn notify(&self, notice: Notice) {
        self.notices.lock().unwrap().push(notice);
    }
    fn withdraw(&self, id: &str) {
        self.withdrawn.lock().unwrap().push(id.to_string());
    }
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("n4n0-mobile-devices-{name}-{}-{}", std::process::id(), unix_ms()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn phone(dir: &Path, name: &'static str) -> Arc<Phone> {
    Arc::new(Phone { dir: dir.join(name), name, store: Arc::new(Keyed::new(MemoryHolder::default())), notices: Mutex::default(), withdrawn: Mutex::default(), locked: AtomicBool::new(false) })
}

fn identity(member: u64) -> Identity {
    Identity { api: "http://test.invalid".into(), env: "development".into(), member, token: "t".into() }
}

/// An actor driven by hand (no thread): the test decides when each turn happens.
fn actor(host: Arc<Phone>, fake: Arc<Fake>, on: bool, member: u64) -> Actor {
    let (tx, _rx) = mpsc::channel();
    // The receiver is dropped: the actor's own sends go nowhere, as with an app that is quitting.
    let prefs_file = host.dir.join("devices-phone.json");
    let mut a = Actor { mobile_data: Arc::default(), #[cfg(feature = "link")] media: Arc::default(), host, connector: fake, prefs_file, prefs: Prefs { sync: on, ..Default::default() }, identity: Some(identity(member)), account: None, offered: None, offered_at: None, foreground: true, view: Arc::default(), tx, trouble: None, troubles: 0, busy: false, turned: None };
    a.turn();
    a
}

fn view(a: &Actor) -> View {
    a.view.lock().unwrap().clone()
}

fn fake() -> Arc<Fake> {
    let srv = MemServer::default();
    srv.set_now(1_800_000_000_000);
    Arc::new(Fake { srv, offered: AtomicBool::new(true), reachable: AtomicBool::new(true) })
}

/// The first device of the member: there by itself, with nothing pressed.
fn first(a: &mut Actor) {
    assert_eq!(view(a).state, State::Member, "{:?}", view(a).trouble);
}

/// `new` joins `old`'s devices with nothing pressed on either.
fn joins(old: &mut Actor, new: &mut Actor) {
    for _ in 0..6 {
        new.turn();
        old.turn();
    }
    assert_eq!(view(new).state, State::Member, "{:?}", view(new).trouble);
}

#[test]
fn on_until_switched_off_and_off_makes_nothing() {
    let d = temp("off");
    let f = fake();
    assert_eq!(Prefs::default(), Prefs { sync: true, name: String::new(), mobile_data: false });
    // Earlier builds wrote `sync: false` whether anybody chose it or not: no choice. The new name is one.
    let kept = d.join("kept.json");
    std::fs::write(&kept, r#"{"sync":false,"name":"Pocket","link":true}"#).unwrap();
    assert_eq!(Prefs::load_from(&kept), Prefs { sync: true, name: "Pocket".into(), mobile_data: false });
    let off = Prefs { sync: false, ..Default::default() };
    off.save_to(&kept).unwrap();
    assert_eq!(Prefs::load_from(&kept), off);

    let p = phone(&d, "a");
    let mut a = actor(p.clone(), f.clone(), false, 7);
    let v = view(&a);
    assert_eq!(v.state, State::Off);
    assert_eq!(v.offered, Some(true), "the offer is asked whatever the switch says");
    assert!(!p.dir.exists(), "no key, no file while it is off");
    a.act(Action::Switch(true));
    assert_eq!(view(&a).state, State::Member, "the first device needs nobody");
    assert!(file_of(&p.dir, &identity(7)).exists());
    // Off again: nothing runs, the choice is kept, and what was kept stays for the next time.
    a.act(Action::Switch(false));
    assert_eq!(view(&a).state, State::Off);
    assert!(!Prefs::load_from(&p.dir.join("devices-phone.json")).sync, "the choice is kept");
    assert!(file_of(&p.dir, &identity(7)).exists());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn not_offered_by_orbiters_shows_nothing_and_keeps_nothing() {
    let d = temp("gate");
    let f = fake();
    f.offered.store(false, Ordering::SeqCst);
    let p = phone(&d, "a");
    let a = actor(p.clone(), f.clone(), true, 7);
    assert_eq!(view(&a).state, State::Absent);
    assert_eq!(view(&a).offered, Some(false));
    assert!(!p.dir.exists(), "Orbiters says no: no key is made");
    // Not reachable is not a no: not known, nothing made either.
    let g = fake();
    g.reachable.store(false, Ordering::SeqCst);
    let q = phone(&d, "b");
    let b = actor(q.clone(), g, true, 7);
    assert_eq!(view(&b).offered, None);
    assert_eq!(view(&b).state, State::Connecting);
    assert!(!q.dir.exists());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_second_device_joins_by_itself_and_the_first_says_so_once() {
    let d = temp("join");
    let f = fake();
    let (pa, pb) = (phone(&d, "Ada's iPhone"), phone(&d, "Ada's iPad"));
    let mut a = actor(pa.clone(), f.clone(), true, 7);
    first(&mut a);
    let mut b = actor(pb.clone(), f.clone(), true, 7);
    assert_eq!(view(&b).state, State::Joining, "until the first one's next turn");
    joins(&mut a, &mut b);
    let (va, vb) = (view(&a), view(&b));
    assert_eq!(va.devices.len(), 1);
    assert_eq!(va.devices[0].name, "Ada's iPad");
    assert_eq!(va.devices[0].platform, "ios");
    assert_eq!(vb.devices[0].name, "Ada's iPhone");
    let said: Vec<_> = pa.notices.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].body, "Ada's iPad joined your devices. You can remove it in Settings under My devices.");
    assert!(pb.notices.lock().unwrap().is_empty(), "the one that joined is told nothing");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn it_waits_longer_while_orbiters_does_not_answer() {
    let d = temp("wait");
    let f = fake();
    let mut a = actor(phone(&d, "a"), f.clone(), true, 7);
    first(&mut a);
    a.account.as_mut().unwrap().failures = 1;
    let once = a.wait();
    a.account.as_mut().unwrap().failures = 4;
    assert!(a.wait() > once);
    a.account.as_mut().unwrap().failures = 90;
    assert_eq!(a.wait(), RETRY_MOST);
    a.turn();
    assert_eq!(a.account.as_ref().unwrap().failures, 0, "one that worked starts it over");
    let _ = std::fs::remove_dir_all(d);
}

/// What a computer writes when it receives an invite and a friend alert (the desktop's `note_into` shapes).
fn computer_writes(a: &mut Actor, now_s: i64) {
    let acc = a.account.as_mut().unwrap();
    let invite = json!({ "account": "usr_owner", "invite": { "id": "not_1", "kind": "Invite", "from_id": "usr_x", "from_name": "Mira Vale", "from_icon": "", "place": { "world_id": "wrld_1", "world_name": "Test Lounge", "world_picture": "", "instance_id": "1~private", "access": "Invite", "region": "eu" }, "message": "come over", "received_at": now_s } });
    acc.engine.write(&Engine::op_id(), "invite", "not_1", invite, false, INVITE_TTL, unix_ms()).unwrap();
    let alert = json!({ "account": "usr_owner", "friend": "usr_y", "name": "Jun Okabe", "when": "online", "every": false, "made_at": 1, "armed": true, "fired": 0 });
    acc.engine.write(&Engine::op_id(), "alert", "usr_owner|usr_y|1", alert, false, LONG_TTL, unix_ms()).unwrap();
    acc.engine.write(&Engine::op_id(), "dismissed", "boop:b1", json!({ "at": 1 }), false, LONG_TTL, unix_ms()).unwrap();
    a.turn();
}

#[test]
fn what_another_device_received_shows_here_is_announced_once_and_is_put_away_everywhere() {
    let d = temp("shared");
    let f = fake();
    let (pa, pb) = (phone(&d, "PC"), phone(&d, "Phone"));
    let mut a = actor(pa.clone(), f.clone(), true, 7);
    first(&mut a);
    let mut b = actor(pb.clone(), f.clone(), true, 7);
    joins(&mut a, &mut b);
    let server_now_s = 1_800_000_000;
    computer_writes(&mut a, server_now_s);
    b.turn();
    let v = view(&b);
    assert_eq!(v.invites.len(), 1);
    assert_eq!((v.invites[0].from.as_str(), v.invites[0].world.as_str(), v.invites[0].message.as_str(), v.invites[0].request), ("Mira Vale", "Test Lounge", "come over", false));
    assert_eq!(v.alerts, vec![AlertRow { source: "usr_owner|usr_y|1".into(), name: "Jun Okabe".into(), when: "comes online".into(), every: false }]);
    assert_eq!(v.put_away, 1);
    let told: Vec<Notice> = pb.notices.lock().unwrap().iter().filter(|n| n.id.starts_with("invite:")).cloned().collect();
    assert_eq!(told, vec![Notice { id: "invite:not_1".into(), title: "Mira Vale invites you".into(), body: "Test Lounge: come over".into() }]);
    assert!(pa.notices.lock().unwrap().iter().all(|n| !n.id.starts_with("invite:")), "the device that wrote it is not told of its own");
    b.turn();
    assert_eq!(pb.notices.lock().unwrap().iter().filter(|n| n.id.starts_with("invite:")).count(), 1, "once");

    // Put away on the phone: gone on the computer too, as a tombstone naming the account it was shown under.
    b.act(Action::HideInvite("not_1".into()));
    assert!(view(&b).invites.is_empty());
    a.turn();
    assert!(view(&a).invites.is_empty());
    let r = a.account.as_ref().unwrap().engine.record("invite", "not_1").cloned().unwrap();
    assert!(r.deleted);
    assert_eq!(r.body, json!({ "at_vrchat": false, "account": "usr_owner" }));

    // A friend alert stopped on the phone is stopped everywhere.
    b.act(Action::StopAlert("usr_owner|usr_y|1".into()));
    a.turn();
    assert!(view(&a).alerts.is_empty() && view(&b).alerts.is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_old_invite_is_listed_and_not_announced() {
    let d = temp("old");
    let f = fake();
    let pb = phone(&d, "Phone");
    let mut a = actor(phone(&d, "PC"), f.clone(), true, 7);
    first(&mut a);
    let mut b = actor(pb.clone(), f.clone(), true, 7);
    joins(&mut a, &mut b);
    computer_writes(&mut a, 1_800_000_000 - 3600);
    b.turn();
    assert_eq!(view(&b).invites.len(), 1);
    assert!(pb.notices.lock().unwrap().iter().all(|n| !n.id.starts_with("invite:")));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn removed_by_another_device_it_keeps_what_it_had_and_start_again_makes_a_new_key() {
    let d = temp("remove");
    let f = fake();
    let pb = phone(&d, "Phone");
    let mut a = actor(phone(&d, "PC"), f.clone(), true, 7);
    first(&mut a);
    let mut b = actor(pb.clone(), f.clone(), true, 7);
    joins(&mut a, &mut b);
    a.turn();
    let phone_id = view(&a).devices[0].id.clone();
    #[cfg(feature = "link")]
    let media = super::direct::media_dirs(&*b.host, &b.account.as_ref().unwrap().engine);
    #[cfg(feature = "link")]
    assert!(b.media.lock().unwrap().is_some() && media.cache.is_dir() && media.ledger.is_dir());
    a.act(Action::Remove(phone_id.clone()));
    assert!(view(&a).devices.is_empty());
    b.turn();
    assert_eq!(view(&b).state, State::Removed);
    #[cfg(feature = "link")]
    assert!(b.media.lock().unwrap().is_none() && !media.cache.exists() && !media.ledger.exists(), "the computers' photos and videos are forgotten with them");
    assert!(pb.notices.lock().unwrap().iter().any(|n| n.body.contains("no longer among your devices")));
    // It stays out however often it turns: it never comes back by itself.
    for _ in 0..4 {
        b.turn();
        a.turn();
    }
    assert_eq!(view(&b).state, State::Removed);
    assert!(view(&a).devices.is_empty());
    b.act(Action::Forget);
    let v = view(&b);
    assert_eq!(v.state, State::Joining, "started again by the person: a new device");
    assert_ne!(v.this_id, phone_id, "with a new key");
    joins(&mut a, &mut b);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_key_survives_a_restart_and_a_locked_store_never_makes_a_new_one() {
    let d = temp("restart");
    let f = fake();
    let p = phone(&d, "Phone");
    let mut a = actor(p.clone(), f.clone(), true, 7);
    first(&mut a);
    let id = view(&a).this_id.clone();
    drop(a);
    // The store refuses (locked): said, nothing made, the file untouched.
    p.locked.store(true, Ordering::SeqCst);
    let before = std::fs::read(file_of(&p.dir, &identity(7))).unwrap();
    let b = actor(p.clone(), f.clone(), true, 7);
    assert!(matches!(view(&b).state, State::Unavailable(_)));
    assert_eq!(std::fs::read(file_of(&p.dir, &identity(7))).unwrap(), before);
    drop(b);
    p.locked.store(false, Ordering::SeqCst);
    let c = actor(p.clone(), f.clone(), true, 7);
    assert_eq!(view(&c).state, State::Member);
    assert_eq!(view(&c).this_id, id, "the same device after a restart");
    // Another account on the same phone has its own file and sees nothing of the first.
    let mut other = actor(p.clone(), f.clone(), true, 8);
    assert_ne!(view(&other).this_id, id);
    first(&mut other);
    assert!(view(&other).devices.is_empty() && view(&other).invites.is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_file_sealed_by_another_key_is_an_error_and_is_never_replaced() {
    let d = temp("otherkey");
    let f = fake();
    let p = phone(&d, "Phone");
    let mut a = actor(p.clone(), f.clone(), true, 7);
    first(&mut a);
    drop(a);
    let path = file_of(&p.dir, &identity(7));
    let before = std::fs::read(&path).unwrap();
    // The phone's key is gone (a backup restored on another phone: the Keychain item does not travel).
    let restored = Arc::new(Phone { dir: p.dir.clone(), name: "Phone", store: Arc::new(Keyed::new(MemoryHolder::default())), notices: Mutex::default(), withdrawn: Mutex::default(), locked: AtomicBool::new(false) });
    let b = actor(restored, f.clone(), true, 7);
    assert!(matches!(view(&b).state, State::Unavailable(_)), "{:?}", view(&b).state);
    assert_eq!(std::fs::read(&path).unwrap(), before, "never written over");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_gate_withdrawn_stops_it_and_removes_nothing() {
    let d = temp("withdrawn");
    let f = fake();
    let p = phone(&d, "Phone");
    let mut a = actor(p.clone(), f.clone(), true, 7);
    first(&mut a);
    f.offered.store(false, Ordering::SeqCst);
    a.act(Action::Retry);
    assert_eq!(view(&a).state, State::Absent);
    assert!(a.account.is_none());
    assert!(file_of(&p.dir, &identity(7)).exists());
    f.offered.store(true, Ordering::SeqCst);
    a.act(Action::Retry);
    assert_eq!(view(&a).state, State::Member);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn nothing_is_asked_while_the_app_is_not_in_front() {
    let d = temp("background");
    let f = fake();
    let mut a = actor(phone(&d, "PC"), f.clone(), true, 7);
    first(&mut a);
    let mut b = actor(phone(&d, "Phone"), f.clone(), true, 7);
    joins(&mut a, &mut b);
    b.foreground = false;
    computer_writes(&mut a, 1_800_000_000);
    b.turn();
    assert!(view(&b).invites.is_empty(), "suspended: nothing read");
    b.foreground = true;
    b.turn();
    assert_eq!(view(&b).invites.len(), 1, "caught up when it comes back");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_thread_takes_presses_and_stops() {
    let d = temp("thread");
    let f = fake();
    let p = phone(&d, "Phone");
    let devices = Devices::start(p.clone(), f.clone(), p.dir.join("devices-phone.json"));
    devices.set_identity(Some(identity(7)));
    let until = Instant::now() + Duration::from_secs(10);
    while devices.view().state != State::Member && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(devices.view().state, State::Member);
    devices.set_identity(None);
    let until = Instant::now() + Duration::from_secs(10);
    while devices.view().state != State::SignedOut && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(devices.view().state, State::SignedOut);
    devices.stop();
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn names_as_shown() {
    assert_eq!(clean_name("  Ada's\u{7} iPhone\n"), "Ada's iPhone");
    assert_eq!(clean_name(&"x".repeat(100)).len(), 64);
    assert_eq!(platform_name("ios"), "iPhone");
    assert_eq!(when_words("online"), "comes online");
    assert!(invite_row("i", &json!({ "at_vrchat": false })).is_none(), "a tombstone's body is no invite");
    assert!(format!("{:?}", identity(7)).contains("member") && !format!("{:?}", Identity { token: "secret-token".into(), ..identity(7) }).contains("secret-token"));
}
