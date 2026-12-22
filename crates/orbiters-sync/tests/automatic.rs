use orbiters_sync::{engine::Engine, log::Ctx, mem::MemServer, DeviceKey};
#[test]
fn automatic_join_removal_and_recovery() {
    let ctx = Ctx {env:"development".into(),member:73};
    let server = MemServer::default();
    let make = || Engine::new(ctx.clone(), DeviceKey::generate(), Default::default());
    let (mut a,mut b,mut c)=(make(),make(),make());
    let step = |e:&mut Engine, now| {
        server.set_now(now);
        let mut s=server.conn(&ctx,e.id());
        e.sync(&mut s,now).unwrap();
        e.automatic(&mut s,"Device","macos",now).unwrap();
    };
    for n in 1..10 {step(&mut a,n);step(&mut b,n);}
    assert!(a.ready() && b.ready());
    assert_eq!(a.roster(),b.roster());
    assert_eq!(a.roster().len(),2);
    a.remove(&mut server.conn(&ctx,a.id()),&b.id(),11).unwrap();
    for n in 12..22 {step(&mut a,n);step(&mut b,n);step(&mut c,n);}
    assert!(!b.member());
    assert!(c.ready());
    let mut fresh=make();
    step(&mut fresh,90_000_000);
    assert!(fresh.ready());
    step(&mut b,90_000_001);
    assert!(!b.member());
}
