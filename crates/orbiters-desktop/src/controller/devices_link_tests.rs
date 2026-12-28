//! The direct link (stream L) on two of this app's real controllers, end to end in one process: each with its account's actor
//! on the in-memory reference server (`orbiters_sync::mem`), paired through the presses the card sends, and each actor
//! running the real link over loopback. The link admits the verified roster only, finds the other through the account's
//! encrypted `link` items, carries a request and a blob, says how each device is reached, and after a removal closes every
//! connection and refuses the removed device again.

use super::*;
use crate::device_link_view::LinkLine;
use orbiters_link::{wire, FetchReason, Reply};
use std::time::{Duration, Instant};

fn link_on(d: &Dev) {
    d.ctl.devices.locked().start_network = true;
    d.ctl.update(|s| s.settings.devices.sync = true);
}

fn link_id(d: &Dev) -> orbiters_link::DeviceId {
    orbiters_link::DeviceId::from_bytes(d.actor.engine.id().as_bytes()).unwrap()
}

/// Pumps both actors until `done` holds (the links run on their own threads meanwhile).
fn until(a: &mut Dev, b: &mut Dev, what: &str, done: impl Fn(&Dev, &Dev) -> bool) {
    let start = Instant::now();
    while !done(a, b) {
        if start.elapsed() > Duration::from_secs(20) {
            for d in [&*a, &*b] {
                let e = &d.actor.engine;
                let st = d.actor.direct.as_ref().map(|l| l.running().status().borrow().clone());
                eprintln!(
                    "{}: link items {}, read_all {}, outbox {:?}, status {:?}, shown {:?}",
                    e.id(),
                    e.records("link").len(),
                    orbiters_sync::link::read_all(e).len(),
                    e.st.outbox.iter().map(|p| p.kind.clone()).collect::<Vec<_>>(),
                    st,
                    d.status().devices.iter().map(|x| x.link).collect::<Vec<_>>()
                );
            }
            panic!("waited too long for: {what}");
        }
        a.pump();
        b.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn two_members_link_directly_and_a_removed_one_is_cut_off() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    // The manual harness has not started the link yet.
    a.pump();
    assert!(a.actor.direct.is_none() && a.status().devices.iter().all(|d| d.link.is_none()));
    link_on(&a);
    link_on(&b);
    until(&mut a, &mut b, "both links running", |a, b| a.actor.direct.is_some() && b.actor.direct.is_some());
    // The link's identity is the account's device key.
    assert_eq!(a.actor.direct.as_ref().unwrap().running().id(), link_id(&a));
    // Each finds the other through the account's items and connects: on this computer's network.
    until(&mut a, &mut b, "each sees the other on the network", |a, b| {
        a.status().devices.iter().any(|d| d.link == Some(LinkLine::Lan)) && b.status().devices.iter().any(|d| d.link == Some(LinkLine::Lan))
    });
    let (ida, idb) = (link_id(&a), link_id(&b));
    let reply = a.actor.direct.as_ref().unwrap().running().block_on(|l| l.call(idb, wire::PING, &[]));
    assert_eq!(reply.unwrap(), Reply::Ok(Default::default()));
    // A blob b serves, fetched by a.
    let dir = orbiters_core::paths::local_data_root().join("link-e2e-served");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("picture.png");
    std::fs::write(&file, vec![7u8; 300_000]).unwrap();
    let source = orbiters_link::memory::MemorySource::new();
    let hash = source.add(file.clone()).unwrap();
    b.actor.direct.as_ref().unwrap().serve(source);
    let got = a.actor.direct.as_ref().unwrap().running().block_on(|l| l.fetch_blob(idb, hash, FetchReason::Asked)).unwrap();
    assert_eq!(std::fs::read(got).unwrap(), std::fs::read(&file).unwrap());

    // a removes b: a's roster loses it at once, every connection to it closes, and b is refused again.
    let b_id = b.actor.engine.id().to_string();
    a.press(Action::Remove(b_id.clone()));
    assert!(!a.actor.engine.roster().contains(&b.actor.engine.id()));
    let a_link = a.actor.direct.as_ref().unwrap().running();
    let start = Instant::now();
    while a_link.block_on(|l| async move { l.connections(idb) }) > 0 {
        assert!(start.elapsed() < Duration::from_secs(5), "a connection to the removed device stayed open");
        std::thread::sleep(Duration::from_millis(20));
    }
    // b, before it even learns it was removed, cannot get back in.
    let refused_before = a_link.block_on(|l| async move { l.counters().handshakes_refused.load(std::sync::atomic::Ordering::Relaxed) });
    let again = b.actor.direct.as_ref().unwrap().running().block_on(|l| l.call(ida, wire::PING, &[]));
    assert!(!matches!(again, Ok(Reply::Ok(_))), "{again:?}");
    let refused_after = a_link.block_on(|l| async move { l.counters().handshakes_refused.load(std::sync::atomic::Ordering::Relaxed) });
    assert!(refused_after > refused_before || matches!(again, Err(_)), "refused at the handshake");
    // Once b learns it, its link stops (it is no longer a member).
    b.pump();
    assert_eq!(b.status().state, State::Removed);
    assert!(b.actor.direct.is_none());
}

/// Batch 1239: the link's only worker died (its event queue was closed under it) and the devices stayed apart until the app was
/// started again. It is noticed, made again by itself, and the devices reach each other again.
#[test]
fn a_link_whose_worker_died_is_made_again_by_itself() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    link_on(&a);
    link_on(&b);
    let lan = |d: &Dev| d.status().devices.iter().any(|d| d.link == Some(LinkLine::Lan));
    until(&mut a, &mut b, "each reaches the other", |a, b| lan(a) && lan(b));
    let made_again = |a: &Dev, before: &std::sync::Weak<orbiters_link::Background>, deaths: u32| {
        a.actor.direct.as_ref().is_some_and(|l| !l.died()) && before.upgrade().is_none_or(|old| old.died()) && a.actor.link_deaths_all == deaths
    };
    let idb = link_id(&b);
    let first = a.actor.direct.as_ref().unwrap().background();
    // Something waits on the link as it dies, with a timeout only the dead worker could end.
    let waiting = first.upgrade().unwrap();
    let waits = std::thread::spawn(move || {
        waiting.try_block_on(|l| async move { tokio::time::timeout(Duration::from_secs(4), async { l.id(); std::future::pending::<()>().await }).await }).is_err()
    });
    // Longer than two dials that cross: what b still holds is not taken for one of those.
    std::thread::sleep(Duration::from_millis(3500));
    a.actor.direct.as_ref().unwrap().lose_worker();
    until(&mut a, &mut b, "a's link made again", |a, _| made_again(a, &first, 1));
    assert!(waits.join().unwrap(), "what waited on the dead link was let go of");
    until(&mut a, &mut b, "each reaches the other again", |a, b| lan(a) && lan(b));
    let reply = a.actor.direct.as_ref().unwrap().running().block_on(|l| l.call(idb, wire::PING, &[]));
    assert_eq!(reply.unwrap(), Reply::Ok(Default::default()));
    // The one made again is watched as the first was.
    let second = a.actor.direct.as_ref().unwrap().background();
    a.actor.direct.as_ref().unwrap().lose_worker();
    until(&mut a, &mut b, "a's second link made again", |a, _| made_again(a, &second, 2));
}

#[test]
fn the_link_stops_with_its_account_s_actor() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    link_on(&a);
    link_on(&b);
    until(&mut a, &mut b, "a's link running", |a, _| a.actor.direct.is_some());
    // Switched off: the link ends at the next turn.
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    assert!(a.actor.direct.is_none());
    // An account switch drops the actor, and its link with it (the drop closes the endpoint).
    link_on(&a);
    a.pump();
    assert!(a.actor.direct.is_some());
    drop(a);
}

/// B6: a call back asked by a device whose clock is six hours behind: its operation id is one the production route takes
/// (random, nothing about who asks whom in clear), and the device asked acts on it — its life is judged by the server's clock.
#[test]
fn a_call_back_asked_by_a_device_whose_clock_is_hours_off_is_delivered_and_acted_on() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    a.actor.skew = -6 * 3600 * 1000;
    a.pump();
    link_on(&a);
    link_on(&b);
    until(&mut a, &mut b, "both links running", |a, b| a.actor.direct.is_some() && b.actor.direct.is_some());
    let to = *b.actor.engine.id().as_bytes();
    let now = a.actor.now();
    let ask = crate::device_link::ToActor::AskDial(to, wire::alpn_code(wire::ALPN_RPC));
    a.actor.direct.as_mut().unwrap().message(ask, &mut a.actor.engine, now);
    a.pump();
    assert!(a.actor.engine.parked().is_empty(), "taken by the server");
    let b_id = b.actor.engine.id().to_string();
    for (_, _, op, _, _) in srv.0.lock().unwrap().accepted.iter() {
        assert!(op.len() <= 64 && !op.contains(&b_id) && !op.contains('>'), "an operation id in clear: {op}");
    }
    until(&mut a, &mut b, "b acted on the call back", |_, b| b.actor.direct.as_ref().is_some_and(|l| l.dialed() > 0));
}

#[test]
fn an_address_arriving_after_the_first_miss_needs_no_more_server_turns() {
    let (mut a, mut b) = two(&MemServer::default());
    link_on(&a);
    a.pump();
    let link = a.actor.direct.as_ref().unwrap().running();
    let id = link_id(&b);
    let start = Instant::now();
    while !matches!(link.status().borrow().peers.get(&id), Some(orbiters_link::PeerPath::Unreachable)) {
        assert!(start.elapsed() < Duration::from_secs(25));
        std::thread::sleep(Duration::from_millis(25));
    }
    link_on(&b);
    b.pump();
    let addr = b.actor.direct.as_ref().unwrap().running().block_on(|l| async move { l.addr() });
    link.block_on(|l| async move { l.add_address(addr) });
    let start = Instant::now();
    while link.block_on(|l| async move { l.connections(id) }) == 0 {
        assert!(start.elapsed() < Duration::from_secs(10), "waited for the old five-minute timer");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Orbiters answers slowly and the account's thread waits for it: a press about a 3D view still reaches the other computer, and what became
/// of it still shows. The thread stands still here: nobody pumps it.
#[test]
fn a_3d_view_is_sent_and_stopped_while_the_server_keeps_the_actor_waiting() {
    use orbiters_device_reconstruct::{Command as Remote, Target};
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    link_on(&a);
    link_on(&b);
    until(&mut a, &mut b, "a sees b as a computer that can", |a, _| a.status().reconstruction.is_some_and(|r| !r.computers.is_empty()));
    let root = std::env::temp_dir().join(format!("orbiters-past-the-server-{}", uuid::Uuid::new_v4()));
    let dir = root.join("Palm Bay");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"), "{}").unwrap();
    a.ctl.update(|s| s.settings.sessions_dir = root.clone());
    // What this thread was told before stands in its line; nothing takes it out from here on.
    let press = |action| a.ctl.devices_command(crate::devices::Command { generation: a.ctl.view().devices.generation, action: Action::Reconstruct(action) });
    let rows = || a.ctl.view().devices.reconstruction.as_ref().map_or(0, |r| r.jobs.iter().filter(|j| j.dir == dir).count());
    let quickly = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(5), "{what}: a press waits no longer");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    press(Remote::Make { dir: dir.clone(), target: Target::Device(b.actor.engine.id().to_string()), wait: true });
    quickly("it has a row", &|| rows() == 1);
    // Not a capture that can go: over at once, and put away as fast.
    quickly("and what became of it", &|| {
        a.ctl.view().devices.reconstruction.as_ref().is_some_and(|r| r.jobs.iter().any(|j| matches!(j.state, orbiters_device_reconstruct::State::Failed(_) | orbiters_device_reconstruct::State::Stopped)))
    });
    press(Remote::Dismiss(dir.clone()));
    quickly("it is gone", &|| rows() == 0);
    // Switched off or signed out, nothing of the link writes into the view any more.
    let generation = a.ctl.view().devices.generation;
    a.ctl.stop_devices();
    a.ctl.devices_command(crate::devices::Command { generation, action: Action::Reconstruct(Remote::Make { dir: dir.clone(), target: Target::Here, wait: false }) });
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(rows(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// A member with a single computer has nobody to make a view for: the exchange and its thread start with the second one, or for a request
/// that a restart cut off.
#[test]
fn the_3d_exchange_waits_for_a_second_computer() {
    let srv = MemServer::default();
    let mut a = first(&srv);
    link_on(&a);
    a.pump();
    let runs = |d: &Dev| d.actor.direct.as_ref().is_some_and(|l| l.reconstruction.running());
    assert!(a.actor.direct.is_some() && !runs(&a) && a.status().reconstruction.is_none());
    let mut b = Dev::new(&srv);
    join(&mut a, &mut b, false);
    until(&mut a, &mut b, "it starts with the second", |a, _| runs(a));
}

/// The whole way by hand, with the real worker: two of this app's controllers on loopback, each with its own captures. `ORBITERS_REAL_CAPTURE`
/// names a capture without a 3D view (it is copied, never written), and `orbiters-reconstruct` lies beside this program. Made there and back
/// whole; the line cut on its way there and while it trains; stopped here; stopped there; the same one pressed twice.
#[test]
#[ignore = "needs a graphics card, the reconstruction worker and a capture"]
fn a_real_capture_is_made_on_the_other_computer() {
    use orbiters_core::reconstruction as rec;
    use orbiters_device_reconstruct::{Reason, State};
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let to = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy(&e.path(), &to)
            } else {
                std::fs::copy(e.path(), to).unwrap();
            }
        }
    }
    let source = std::path::PathBuf::from(std::env::var_os("ORBITERS_REAL_CAPTURE").expect("ORBITERS_REAL_CAPTURE"));
    let root = std::env::temp_dir().join(format!("orbiters-real-3d-{}", uuid::Uuid::new_v4()));
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    for (d, name) in [(&a, "asks"), (&b, "helps")] {
        let captures = root.join(name);
        std::fs::create_dir_all(&captures).unwrap();
        d.ctl.update(|s| {
            s.settings.sessions_dir = captures.clone();
        });
        link_on(d);
    }
    until(&mut a, &mut b, "a sees b as a computer that can", |a, _| a.status().reconstruction.is_some_and(|r| r.computers.iter().any(|c| c.refusal.is_none())));
    let there = b.actor.engine.id().to_string();
    let lent_to = b.ctl.clone();
    let lent = move || lent_to.view().devices.reconstruction.as_ref().and_then(|r| r.jobs.iter().find(|j| j.incoming).map(|j| j.dir.clone()));
    // Every step of the asking computer's row, with when; `at` may act once as it goes by.
    let follow = |a: &mut Dev, b: &mut Dev, dir: &std::path::Path, at: &mut dyn FnMut(&Dev, &Dev, &orbiters_device_reconstruct::Job), done: &dyn Fn(&Dev) -> bool| {
        let (start, mut last, mut pumped) = (Instant::now(), None, Instant::now());
        while !done(a) {
            assert!(start.elapsed() < Duration::from_secs(420), "stands still at {last:?}");
            let job = a.ctl.view().devices.reconstruction.as_ref().and_then(|r| r.jobs.iter().find(|j| j.dir == dir).cloned());
            if let Some(job) = job {
                let now = (job.state, job.first, job.progress / 200);
                if last != Some(now) {
                    println!("{:7.2} s  {:?}, {} permille, {} MB there, {} MB back, first view {}", start.elapsed().as_secs_f32(), job.state, job.progress, job.sent >> 20, job.received >> 20, job.first);
                    last = Some(now);
                }
                at(a, b, &job);
            }
            if pumped.elapsed() > Duration::from_secs(1) {
                a.pump();
                b.pump();
                pumped = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        start.elapsed()
    };
    let asks = |name: &str| {
        let dir = root.join("asks").join(name);
        copy(&source, &dir);
        dir
    };
    let put_away = |lent_dir: &std::path::Path| {
        let since = Instant::now();
        while lent_dir.exists() {
            assert!(since.elapsed() < Duration::from_secs(15), "what the helping computer had of it stays");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let whole = |ctl: &Shared, dir: &std::path::Path| {
        let report = rec::read_report(dir).expect("a finished view");
        assert_eq!(report.made_on.as_deref(), Some(there.as_str()));
        assert!(rec::dir(dir).join(rec::PLY_FILE).is_file() && rec::read_preview(dir).is_some());
        // The first view goes right after the finished one is in its place.
        let since = Instant::now();
        while rec::first_dir(dir).exists() {
            assert!(since.elapsed() < Duration::from_secs(10), "the first view stays beside the finished one");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_dir(rec::dir(dir).join(rec::HELD_OUT_DIR)).unwrap().count(), report.held_out_keyframes.len());
        assert!(ctl.view().reconstruction.is_none() && ctl.view().reconstruct_queue.is_empty(), "nothing of it was made here");
        println!("  {} splats, {:?} dB held out, {} steps", report.gaussians, report.psnr_held_out, report.iterations);
        // More training while nobody is here takes it as one of its own.
        assert_eq!(rec::may_improve(dir), report.held_out_keyframes.len() >= rec::LEAST_TO_IMPROVE);
    };

    println!("whole, pressed twice");
    let dir = asks("Whole");
    a.ctl.reconstruct_on(dir.clone(), Some(there.clone())).unwrap();
    a.ctl.reconstruct_on(dir.clone(), Some(there.clone())).unwrap();
    let mut folder = None;
    let took = follow(&mut a, &mut b, &dir, &mut |_, _, _| folder = folder.take().or_else(&lent), &|_| rec::read_report(&dir).is_some());
    println!("  {:.1} s", took.as_secs_f32());
    whole(&a.ctl, &dir);
    put_away(&folder.unwrap());
    let _ = std::fs::remove_dir_all(&dir);

    for (name, when) in [("cut on its way there", State::Sending), ("cut while it trains", State::Running)] {
        println!("{name}");
        let dir = asks(name);
        a.ctl.reconstruct_on(dir.clone(), Some(there.clone())).unwrap();
        let mut cut = false;
        follow(
            &mut a,
            &mut b,
            &dir,
            &mut |a, b, job| {
                if !cut && job.state == when && (when == State::Sending && job.sent > job.total / 3 || job.progress > 300) {
                    cut = true;
                    let (ida, idb) = (link_id(a), link_id(b));
                    a.actor.direct.as_ref().unwrap().running().block_on(|l| async move { l.disconnect(idb) });
                    b.actor.direct.as_ref().unwrap().running().block_on(|l| async move { l.disconnect(ida) });
                    println!("  cut");
                }
            },
            &|_| rec::read_report(&dir).is_some(),
        );
        assert!(cut);
        whole(&a.ctl, &dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    println!("stopped here while it trains");
    let dir = asks("Stopped here");
    a.ctl.reconstruct_on(dir.clone(), Some(there.clone())).unwrap();
    let mut folder = None;
    follow(&mut a, &mut b, &dir, &mut |_, _, _| folder = folder.take().or_else(&lent), &|a| a.ctl.view().away(&dir).is_some_and(|j| j.state == State::Running && j.fraction > 0.35));
    a.ctl.unqueue_reconstruction(&dir);
    let since = Instant::now();
    while a.ctl.view().away(&dir).is_some() || b.ctl.running_reconstruction().is_some() {
        assert!(since.elapsed() < Duration::from_secs(10), "it still trains there");
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("  over in {:.2} s", since.elapsed().as_secs_f32());
    put_away(&folder.unwrap());
    std::thread::sleep(Duration::from_secs(1));
    assert!(a.ctl.view().reconstruct_queue.is_empty() && a.ctl.running_reconstruction().is_none() && !rec::dir(&dir).exists() && !rec::first_dir(&dir).exists(), "stopped is stopped");

    println!("stopped there while it trains");
    let dir = asks("Stopped there");
    a.ctl.reconstruct_on(dir.clone(), Some(there.clone())).unwrap();
    follow(&mut a, &mut b, &dir, &mut |_, _, _| (), &|a| a.ctl.view().away(&dir).is_some_and(|j| j.state == State::Running && j.fraction > 0.35));
    b.ctl.unqueue_reconstruction(&lent().unwrap());
    // It is made here instead, and says why (the training starts a moment before the row has its words).
    let says_why = |a: &Dev| a.ctl.view().devices.reconstruction.as_ref().is_some_and(|r| r.jobs.iter().any(|j| j.dir == dir && j.state == State::Local(Some(Reason::Stopped))));
    follow(&mut a, &mut b, &dir, &mut |_, _, _| (), &|a| a.ctl.running_reconstruction().as_deref() == Some(dir.as_path()) && says_why(a));
    println!("  {}", a.ctl.view().came_home(&dir).unwrap());
    a.ctl.stop_reconstruction();
    let since = Instant::now();
    while a.ctl.running_reconstruction().is_some() || b.ctl.running_reconstruction().is_some() {
        assert!(since.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The packed avatars of one computer, for a test.
#[derive(Default)]
struct Shelf {
    found: Mutex<Option<orbiters_avatar_link::Found>>,
    asked: std::sync::atomic::AtomicUsize,
}

impl orbiters_avatar_link::Shelf for Shelf {
    fn find(&self, _: &str, _: bool) -> Option<orbiters_avatar_link::Found> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.found.locked().clone()
    }
    fn make(&self, _: &str) -> bool {
        false
    }
    fn kept(&self, _: &str) -> Option<std::path::PathBuf> {
        None
    }
}

/// An avatar as a project of the computer has it, packed; and its list and sections.
fn packed_avatar(name: &str) -> (Shelf, orbiters_character::packed::List, Vec<Vec<u8>>) {
    let mut c = orbiters_character::made_up::character(orbiters_character::made_up::Build::HUMAN);
    c.avatar_id = AVATAR.into();
    let (list, parts) = orbiters_character::packed::pack(&c, &|| false).unwrap();
    let packed = orbiters_core::paths::local_data_root().join(format!("link-e2e-{name}.n4a"));
    std::fs::write(&packed, list.file(&parts).unwrap()).unwrap();
    let found = orbiters_avatar_link::Found { chosen: false, saved: 1, packed: Some(packed), current: true };
    (Shelf { found: Mutex::new(Some(found)), ..Default::default() }, list, parts)
}

const AVATAR: &str = "avtr_00000000-0000-4000-8000-00000000000a";

fn shelf_of(d: &Dev, shelf: &Arc<Shelf>) {
    crate::device_link::TEST_SHELVES.locked().insert(d.actor.engine.id().to_string(), shelf.clone());
}
fn want(d: &Dev, avatar: Option<&str>) {
    let action = Action::Avatar(orbiters_avatar_link::Command::Want(avatar.map(Into::into)));
    d.ctl.devices_command(crate::devices::Command { generation: d.ctl.view().devices.generation, action });
}
fn again(d: &Dev) {
    d.ctl.devices_command(crate::devices::Command { generation: d.ctl.view().devices.generation, action: Action::Avatar(orbiters_avatar_link::Command::Again) });
}
fn shares(d: &Dev) -> bool {
    d.actor.direct.as_ref().is_some_and(|l| l.avatars.running())
}

/// A computer of somebody else's, who knows this one's key and where it is and asks with this very code, gets nothing: its avatars are not
/// even looked for.
#[test]
fn a_computer_of_another_account_gets_no_avatar() {
    use orbiters_link::memory::{MemoryBoard, MemoryPeers};
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let theirs = Arc::new(packed_avatar("stranger").0);
    shelf_of(&a, &theirs);
    link_on(&a);
    link_on(&b);
    until(&mut a, &mut b, "it shares with its own", |a, _| shares(a));
    let (board, dir) = (MemoryBoard::new(), std::env::temp_dir().join(format!("orbiters-stranger-{}", uuid::Uuid::new_v4())));
    let mut cfg = orbiters_link::Config::new([77; 32], dir.join("blobs"));
    (cfg.bind, cfg.lan_discovery, cfg.port_mapping) = (orbiters_link::Bind::Loopback, false, false);
    let id = orbiters_link::device_id_of(&[77; 32]);
    let ask = orbiters_avatar_link::Exchange::default();
    let bg = orbiters_link::Background::start(cfg, MemoryPeers::new([link_id(&a)]), board.device(id), orbiters_link::memory::MemorySource::new(), Arc::new(orbiters_link::memory::FixedCost::default()), ask.handlers(orbiters_link::Handlers::new()));
    let bg = Arc::new(bg.unwrap());
    let at = a.actor.direct.as_ref().unwrap().running().block_on(|l| async move { l.addr() });
    bg.block_on(|l| async move { l.add_address(at) });
    let yes: crate::device_pictures::Current = Arc::new(|| true);
    ask.turn(&bg, vec![link_id(&a)], Some(Instant::now() + Duration::from_secs(600)), || orbiters_avatar_link::Host {
        coming: dir.join("coming"),
        current: yes,
        playing: Arc::new(|| false),
        busy: Arc::new(|| false),
        shelf: Arc::new(Shelf::default()),
        worn: Arc::new(|| None),
        wake: Arc::new(|| ()),
        free: Arc::new(|_| Some(1 << 40)),
    });
    ask.want(Some(AVATAR));
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        bg.dial_back(link_id(&a), wire::ALPN_RPC);
        ask.again();
        a.pump();
        b.pump();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(theirs.asked.load(Ordering::SeqCst), 0, "not even looked for");
    assert_eq!(ask.snapshot().map(|s| s.stage), Some(orbiters_avatar_link::Stage::Nowhere));
    ask.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// "Sync" switched off on either of the two: no avatar is sent, and none is asked for.
#[test]
fn no_avatar_moves_with_sync_switched_off() {
    use orbiters_avatar_link::Stage;
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let (mine, theirs) = (Arc::new(Shelf::default()), Arc::new(packed_avatar("sync-off").0));
    shelf_of(&a, &mine);
    shelf_of(&b, &theirs);
    let sync = |d: &Dev, on: bool| d.ctl.update(|s| s.settings.devices.sync = on);
    let stage = |d: &Dev| d.ctl.view().devices.avatar.as_ref().map(|s| s.stage);
    link_on(&a);
    link_on(&b);
    let lan = |d: &Dev| d.status().devices.iter().any(|d| d.link == Some(LinkLine::Lan));
    until(&mut a, &mut b, "both share and reach each other", |a, b| shares(a) && shares(b) && lan(a) && lan(b));
    let quiet = |a: &mut Dev, b: &mut Dev, why: &str| {
        want(a, None);
        want(a, Some(AVATAR));
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1500) {
            // (It asks again and again: silence is not a pause of its own.)
            again(a);
            a.pump();
            b.pump();
            std::thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(theirs.asked.load(Ordering::SeqCst), 0, "{why}");
        assert!(!matches!(stage(a), Some(Stage::Coming | Stage::Small | Stage::All)), "{why}");
    };
    sync(&b, false);
    b.pump();
    quiet(&mut a, &mut b, "off on the computer that has it");
    sync(&a, false);
    a.pump();
    sync(&b, true);
    quiet(&mut a, &mut b, "off on the one that would show it");
    sync(&a, true);
    until(&mut a, &mut b, "both share again", |a, b| shares(a) && shares(b));
    want(&a, Some(AVATAR));
    until(&mut a, &mut b, "it comes with both on", |a, _| stage(a) == Some(Stage::All));
}

/// The avatar a project of the other computer has comes over the real link into this one's view, past the actor; and nothing does once
/// the person shares no projects on either side, or to a computer that left.
#[test]
fn the_avatar_worn_comes_from_the_computer_with_its_project_while_projects_are_shared() {
    use orbiters_avatar_link::Stage;
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let (theirs, list, parts) = packed_avatar("avatar");
    let (mine, theirs) = (Arc::new(Shelf::default()), Arc::new(theirs));
    shelf_of(&a, &mine);
    shelf_of(&b, &theirs);
    let stage = |d: &Dev| d.ctl.view().devices.avatar.as_ref().map(|s| s.stage);
    link_on(&a);
    link_on(&b);
    until(&mut a, &mut b, "both share", |a, b| shares(a) && shares(b));
    want(&a, Some(AVATAR));
    until(&mut a, &mut b, "all of it is here", |a, _| stage(a) == Some(Stage::All));
    let v = a.status().avatar.unwrap();
    let part = |hash| std::fs::read(orbiters_avatar_link::part_file(v.folder.as_ref().unwrap(), hash)).unwrap();
    assert!(v.version == Some(list.version()) && list.sections.iter().zip(&parts).all(|(s, bytes)| part(&s.hash) == *bytes));

    // Not shared any more there: nobody has it, and nobody looked for it.
    want(&a, None);
    let share = |d: &Dev, on: bool| d.ctl.update(|s| s.settings.devices.share_projects = on);
    share(&b, false);
    until(&mut a, &mut b, "it stops there", |_, b| !b.actor.direct.as_ref().unwrap().avatars.running());
    let asked = theirs.asked.load(Ordering::SeqCst);
    want(&a, Some(AVATAR));
    until(&mut a, &mut b, "nowhere", |a, _| stage(a) == Some(Stage::Nowhere));
    assert_eq!(theirs.asked.load(Ordering::SeqCst), asked);
    // Nor here: nothing of it is said, and nothing kept.
    share(&b, true);
    share(&a, false);
    until(&mut a, &mut b, "it stops here", |a, b| stage(a).is_none() && a.status().avatar.is_none() && b.actor.direct.as_ref().unwrap().avatars.running());
    assert_eq!(theirs.asked.load(Ordering::SeqCst), asked);
    share(&a, true);
    until(&mut a, &mut b, "it shares again", |a, _| a.actor.direct.as_ref().unwrap().avatars.running());
    want(&a, Some(AVATAR));
    until(&mut a, &mut b, "it comes again", |a, _| stage(a) == Some(Stage::All));
    // Removed: gone at once, with the link.
    let asked = theirs.asked.load(Ordering::SeqCst);
    let gone = a.actor.engine.id().to_string();
    b.press(Action::Remove(gone));
    want(&a, None);
    want(&a, Some(AVATAR));
    for _ in 0..15 {
        again(&a);
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(theirs.asked.load(Ordering::SeqCst), asked, "a removed computer is told nothing");
}

/// The real Home of one computer and the real link of both: the avatar only the other one has a project of stands there, is kept, and is
/// there with the other one gone. With sharing off it never comes.
#[test]
fn home_shows_the_avatar_of_the_other_computer() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let (theirs, ..) = packed_avatar("home");
    shelf_of(&a, &Arc::new(Shelf::default()));
    shelf_of(&b, &Arc::new(theirs));
    let dir = orbiters_core::paths::local_data_root().join(format!("link-e2e-home-{}", uuid::Uuid::new_v4()));
    let ctx = egui::Context::default();
    // As the window's frame does it.
    let frame = |a: &Dev, home: &mut crate::home_character::Host| {
        let mut snap = (*a.ctl.view()).clone();
        snap.public_avatars.wears = Some(crate::parts::public_avatars::Wears { user: None, avatar: AVATAR.into() });
        home.follow(&ctx, &snap, |_| {});
        for command in home.asks() {
            a.ctl.devices_command(crate::devices::Command { generation: snap.devices.generation, action: Action::Avatar(command) });
        }
        crate::home_character::elsewhere::computer(&snap).map(str::to_string)
    };
    let home = std::cell::RefCell::new(crate::home_character::Host::alone(&dir));
    b.ctl.update(|s| s.settings.devices.share_projects = false);
    link_on(&a);
    link_on(&b);
    until(&mut a, &mut b, "this one asks", |a, _| {
        frame(a, &mut home.borrow_mut());
        a.ctl.view().devices.avatar.as_ref().is_some_and(|v| v.stage == orbiters_avatar_link::Stage::Nowhere)
    });
    assert_eq!(home.borrow().came(), None, "not shared there");

    b.ctl.update(|s| s.settings.devices.share_projects = true);
    let named = std::cell::Cell::new(false);
    until(&mut a, &mut b, "it stands there, sharp", |a, _| {
        named.set(named.get() | frame(a, &mut home.borrow_mut()).is_some());
        home.borrow().came() == Some(true)
    });
    assert!(named.get(), "the computer it comes from has its name");
    until(&mut a, &mut b, "the link knows that it is kept", |a, _| {
        frame(a, &mut home.borrow_mut());
        a.ctl.view().devices.avatar.as_ref().is_some_and(|v| v.stage == orbiters_avatar_link::Stage::Kept)
    });
    // The other one is gone, and this app was started again.
    drop(b);
    let mut home = crate::home_character::Host::alone(&dir);
    let start = Instant::now();
    while home.came() != Some(true) {
        assert!(start.elapsed() < Duration::from_secs(10), "it is not there without the other");
        frame(&a, &mut home);
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The sharp picture of the other computer's project comes over the real link and is kept; it goes with the switch of the shared projects,
/// when the other computer is removed, and on a computer that was removed itself.
#[test]
fn pictures_of_the_others_projects_go_with_sharing_and_with_the_computer() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let root = orbiters_core::paths::local_data_root().join(format!("link-e2e-covers-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    // (A picture behind a link is not read, and the system's folder for tests may be one.)
    let root = root.canonicalize().unwrap();
    for (d, name) in [(&a, "here"), (&b, "there")] {
        let path = root.join(name);
        for (file, text) in [("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 2022.3.22f1\n"), ("ProjectSettings/ProjectSettings.asset", "PlayerSettings:\n"), ("Packages/manifest.json", r#"{"dependencies":{}}"#), ("Packages/vpm-manifest.json", r#"{"dependencies":{},"locked":{}}"#), ("Assets/scene", name)] {
            std::fs::create_dir_all(path.join(file).parent().unwrap()).unwrap();
            std::fs::write(path.join(file), text).unwrap();
        }
        let picture = image::RgbImage::from_fn(480, 360, |x, y| image::Rgb([(x / 2) as u8, (y / 2) as u8, name.len() as u8 * 20]));
        let jpeg = |p: &image::RgbImage| {
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80).encode_image(p).unwrap();
            out
        };
        let file = root.join(format!("{name}.jpg"));
        std::fs::write(&file, jpeg(&picture)).unwrap();
        let small = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, jpeg(&image::imageops::thumbnail(&picture, 96, 72)));
        let source = orbiters_project_sync::pictures::Source { stamp: orbiters_project_sync::file_stamp(&file).unwrap(), path: file, kept: true };
        let list = move || vec![orbiters_project_sync::Local { path: path.clone(), hidden: false, cover_jpeg: small.clone(), picture: Some(source.clone()) }];
        crate::device_link::TEST_PROJECTS.locked().insert(d.actor.engine.id().to_string(), Arc::new(list));
    }
    let folder = |d: &Dev| crate::device_link::covers(d.actor.engine.id());
    let kept = |d: &Dev| std::fs::read_dir(folder(d)).into_iter().flatten().count();
    // As the page asks: for what it shows.
    let ask = |d: &Dev| {
        let v = d.ctl.view();
        let names = v.devices.projects.iter().flat_map(|p| &p.projects).filter(|p| !p.cover_jpeg.is_empty()).map(|p| orbiters_project_sync::pictures::name(&p.cover_jpeg)).collect();
        d.ctl.devices_command(crate::devices::Command { generation: v.devices.generation, action: Action::ProjectPictures(names) });
    };
    // Any command wakes the projects' worker, which looks at the other computer every 12 seconds by itself.
    let woken = std::cell::Cell::new(Instant::now());
    let wake = |a: &Dev, b: &Dev| {
        if woken.get().elapsed() > Duration::from_millis(700) {
            woken.set(Instant::now());
            for d in [a, b] {
                if let Some(link) = &d.actor.direct {
                    link.projects.command(orbiters_project_sync::Command::Dismiss(orbiters_project_sync::Key { device: "none".into(), id: "none".into() }));
                }
            }
        }
    };
    let come = |a: &mut Dev, b: &mut Dev, what: &str| {
        until(a, b, what, |a, b| {
            wake(a, b);
            ask(a);
            ask(b);
            kept(a) == 1 && kept(b) == 1 && a.ctl.view().devices.project_pictures > 0
        })
    };
    link_on(&a);
    link_on(&b);
    come(&mut a, &mut b, "each has the other's picture");
    // The switch, on this one: its own go, the other's stay until it is switched off there.
    let share = |d: &Dev, on: bool| d.ctl.update(|s| s.settings.devices.share_projects = on);
    share(&a, false);
    until(&mut a, &mut b, "gone with the switch", |a, _| kept(a) == 0);
    assert_eq!(kept(&b), 1);
    share(&a, true);
    come(&mut a, &mut b, "it comes again");
    // Removed: gone from the one that removed it, and from the removed one as soon as it learns of it.
    let gone = b.actor.engine.id().to_string();
    a.press(Action::Remove(gone));
    until(&mut a, &mut b, "gone from both", |a, b| {
        ask(a);
        ask(b);
        kept(a) == 0 && kept(b) == 0
    });
    assert_eq!(b.status().state, State::Removed);
    let _ = std::fs::remove_dir_all(&root);
}
