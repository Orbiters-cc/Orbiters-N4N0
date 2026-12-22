use orbiters_sync::{engine::Engine, log::Ctx, mem::MemServer, DeviceKey};
#[test]
fn automatic_join_removal_and_recovery() {
    let ctx = Ctx { env: "development".into(), member: 73 };
    let server = MemServer::default();
    let make = || Engine::new(ctx.clone(), DeviceKey::generate(), Default::default());
    let (mut a, mut b, mut c) = (make(), make(), make());
    let step = |e: &mut Engine, now| {
        server.set_now(now);
        let mut s = server.conn(&ctx, e.id());
        e.sync(&mut s, now).unwrap();
        e.automatic(&mut s, "Device", "macos", now).unwrap();
    };
    for n in 1..10 {
        step(&mut a, n);
        step(&mut b, n);
    }
    assert!(a.ready() && b.ready());
    assert_eq!(a.roster(), b.roster());
    assert_eq!(a.roster().len(), 2);
    a.remove(&mut server.conn(&ctx, a.id()), &b.id(), 11).unwrap();
    for n in 12..22 {
        step(&mut a, n);
        step(&mut b, n);
        step(&mut c, n);
    }
    assert!(!b.member());
    assert!(c.ready());
    let mut fresh = make();
    step(&mut fresh, 90_000_000);
    assert!(fresh.ready());
    a.write("pending", "device", "a", serde_json::json!({"name":"Home"}), false, 300_000, 10).unwrap();
    step(&mut a, 90_000_001);
    assert!(a.st.outbox.iter().any(|op| op.op_id == "pending"));
    for n in 90_000_002..90_000_015 {
        step(&mut fresh, n);
        step(&mut a, n);
    }
    assert!(a.ready() && fresh.roster().contains(&a.id()));
    step(&mut b, 90_000_015);
    assert!(!b.member());
}

#[test]
fn unanswered_offers_never_spend_the_budget_for_failed_signatures() {
    let ctx=Ctx { env:"development".into(),member:71 };
    let server=MemServer::default();
    let make=|| Engine::new(ctx.clone(),DeviceKey::generate(),Default::default());
    let (mut a,mut b)=(make(),make());
    let turn=|e:&mut Engine,now|{
        server.set_now(now);
        let mut srv=server.conn(&ctx,e.id());
        e.sync(&mut srv,now).unwrap();
        e.automatic(&mut srv,"Device","windows",now).unwrap();
    };
    turn(&mut a,1);
    for n in 0..7 {
        let now=2+n*600_001;
        turn(&mut b,now);
        assert!(b.st.failures.is_empty());
        assert!(b.may_pair(now));
    }
    for n in 0..12 {
        turn(&mut a,4_300_000+n);
        turn(&mut b,4_300_000+n);
    }
    assert!(a.ready() && b.ready());
}
