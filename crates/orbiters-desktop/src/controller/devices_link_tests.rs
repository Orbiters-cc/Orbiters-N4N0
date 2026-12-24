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
    let dir = root.join("Palm Point");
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
