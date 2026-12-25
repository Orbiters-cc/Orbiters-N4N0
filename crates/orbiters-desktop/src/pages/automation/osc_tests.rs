//! What the editor of a route makes of what is written in it.

use super::*;

fn editor(route: Route) -> Editor {
    Editor::new(1, Rect::NOTHING, route, None)
}

#[test]
fn what_is_written_becomes_the_route() {
    let mut e = editor(Route::new(From::Port { port: 0, others: false, only: None }, Place::Port { port: 0 }));
    e.from.port = "9020".into();
    e.goes[0].port = "9010".into();
    e.goes[0].path = " /light/* ".into();
    e.base.only = "/face/*".into();
    let (r, wrong) = e.route();
    assert_eq!((wrong, &r.from, r.to[0].place.clone(), r.to[0].path.as_str()), (None, &From::Port { port: 9020, others: false, only: None }, Place::Port { port: 9010 }, "/light/*"));
    // Written and taken away again: nothing changes.
    e.scale = ["0", "1", "0", "0,5"].map(String::from);
    assert!(e.route().0.change.none(), "not asked for");
    e.changes = true;
    assert_eq!(e.route().0.change.scale, Some(Scale { from: [0.0, 1.0], to: [0.0, 0.5] }));
    for (scale, bounds) in [(["0", "1", "", ""], ["", ""]), (["0", "x", "0", "1"], ["", ""]), (["1", "1", "0", "1"], ["", ""]), (["", "", "", ""], ["a", ""])] {
        (e.scale, e.bounds) = (scale.map(String::from), bounds.map(String::from));
        assert!(e.route().1.is_some(), "{scale:?} {bounds:?}");
    }
    (e.scale, e.bounds) = (Default::default(), ["-1".into(), "0.75".into()]);
    let (r, wrong) = e.route();
    assert_eq!((wrong, r.change.least, r.change.most), (None, Some(-1.0), Some(0.75)));
    e.goes[0].kind = Kind::Device;
    assert!(e.route().1.is_some(), "no address yet");
    e.goes[0].ip = "192.168.1.20".into();
    assert_eq!(e.route().0.to[0].place, Place::Device { ip: "192.168.1.20".parse().unwrap(), port: 9010 });
}

#[test]
fn a_route_opened_and_not_touched_is_as_it_was() {
    let route = Route {
        id: 4,
        name: "Lights".into(),
        on: true,
        only: "FaceTracking/*".into(),
        change: Change { scale: Some(Scale { from: [0.0, 1.0], to: [0.0, 255.0] }), least: Some(0.25), most: None, changed: true, send_as: As::Whole },
        to: vec![To { place: Place::Port { port: 9010 }, path: "/face/*".into() }, To { place: Place::Device { ip: Ipv4Addr::new(192, 168, 1, 20), port: 7000 }, path: String::new() }],
        ..Route::new(From::Avatar, Place::Avatar)
    };
    assert_eq!(editor(route.clone()).route(), (route, None));
    let heard = Route { id: 5, ..Route::new(From::Port { port: 9020, others: true, only: Some(Ipv4Addr::new(192, 168, 1, 30)) }, Place::Avatar) };
    assert_eq!(editor(heard.clone()).route(), (heard, None));
}

/// Every kind of end, opened and not touched.
#[test]
fn each_end_is_read_back_as_it_was() {
    let far = Ipv4Addr::new(192, 168, 1, 20);
    let wire = |to, others, slip| Wire { to, port: 3032, slip, others };
    let froms = [
        From::Midi { name: "Pads".into() },
        From::Lights { how: How::Sacn, universe: 4, others: true },
        From::Lights { how: How::ArtNet, universe: 0, others: false },
        From::Wire(wire(Some(Ipv4Addr::LOCALHOST), false, false)),
        From::Wire(wire(Some(far), false, false)),
        From::Wire(wire(None, true, false)),
    ];
    let places = [
        Place::Midi { name: "Pads".into() },
        Place::Lights { how: How::ArtNet, universe: 3, to: Reach::Here },
        Place::Lights { how: How::ArtNet, universe: 3, to: Reach::All },
        Place::Lights { how: How::Sacn, universe: 3, to: Reach::Device(far) },
        Place::Wire(wire(Some(far), false, true)),
        Place::Wire(wire(None, true, true)),
    ];
    for (from, place) in froms.into_iter().zip(places) {
        let route = Route { id: 9, only: "x".into(), ..Route::new(from, place) };
        assert_eq!(editor(route.clone()).route(), (route, None));
    }
}

/// The two ends ask for their range by themselves, and never over what the person wrote or took away.
#[test]
fn a_range_fits_both_ends_until_the_person_says_otherwise() {
    let mut e = editor(Route::new(From::Avatar, Place::Avatar));
    let scale = |e: &Editor| e.route().0.change.scale.map(|s| (s.from[1], s.to[1]));
    e.fit();
    assert!(scale(&e).is_none() && !e.changes);
    e.goes[0].kind = Kind::Lights;
    e.fit();
    assert_eq!(scale(&e), Some((1.0, 255.0)));
    e.from.kind = Kind::Midi;
    e.fit();
    assert_eq!(scale(&e), Some((127.0, 255.0)));
    e.base.only = "1/pitch".into();
    e.goes[0].kind = Kind::Port;
    e.fit();
    assert_eq!(scale(&e), Some((16_383.0, 1.0)));
    (e.from.kind, e.goes[0].kind) = (Kind::Port, Kind::Avatar);
    e.fit();
    assert!(scale(&e).is_none() && !e.changes, "nothing asks for one any more");
    (e.from.kind, e.changes) = (Kind::Midi, true);
    e.scale = ["0", "127", "-1", "1"].map(String::from);
    e.fit();
    assert_eq!(e.scale[2], "-1", "the person's stays");
    let mut e = editor(Route::new(From::Midi { name: "Pads".into() }, Place::Avatar));
    e.fit();
    assert!(e.changes);
    (e.changes, e.scale, e.fitted) = (false, Default::default(), Some(Default::default()));
    e.goes[0].kind = Kind::Lights;
    e.fit();
    assert!(!e.changes, "taken away");
}
