//! Batch 1235 (the owner, in the headset: "a lot of flickering on the pictures profile pics in the socials tab when hovering them"): whatever is
//! pointed at on a page with pictures, every picture its frame draws is there to be drawn. The gallery's few pictures kept at rest had every turn
//! let go of all the page's textures but what plays's; the next full paint made them again, but a paint that reuses the facts shown before (another
//! row pointed at, nothing else changed) drew ids already let go of: every face blank until something else changed on the page.

use super::*;
use orbiters_core::launcher::{Friend, FriendGroup, GroupKind, Look, Presence, Source, Status, Whereabouts};

/// A turn as the headset has it with the graphics card's sheet: everything but the painting on the processor, then the page's frame.
fn gpu_turn(person: &mut Person, time: f64) -> Option<crate::overlay::TessellatedFrame> {
    let snap = person.snap.clone();
    let panels = &mut person.panels;
    let mut places: Vec<Placed> = person.around.map_or_else(Vec::new, |m| Zone::around(m).iter().map(|z| zones::in_units(*z)).collect());
    panels.way_back(person.around, &mut places);
    panels.takeover_place = Some(sized(Zone::Takeover, 1.0));
    panels.back_place = Some(sized(Zone::SheetBack, 1.0));
    panels.set_open(person.around, places, &snap);
    panels.serve_menu(&snap);
    panels.follow(&snap, 0);
    panels.serve_assistant(&snap);
    panels.menu_turn(&snap);
    panels.step_springs(0.011);
    panels.tessellate_takeover_gpu(&snap, time, 255, false).map(|(mut frame, _)| {
        // Nothing draws these frames: what they would hand the graphics card is let go of (egui asserts that it is dealt with).
        frame.textures_delta.clear();
        frame
    })
}

/// The pictures of `frame` (not the letters), and how many of them the interface no longer has.
fn pictures_of(person: &Person, frame: &crate::overlay::TessellatedFrame) -> (usize, usize) {
    let textures = person.panels.stage.canvas.ctx().tex_manager();
    let textures = textures.read();
    let ids: Vec<egui::TextureId> = frame
        .primitives
        .iter()
        .filter_map(|p| if let egui::epaint::Primitive::Mesh(m) = &p.primitive { Some(m.texture_id) } else { None })
        .filter(|id| *id != egui::TextureId::default())
        .collect();
    (ids.len(), ids.iter().filter(|id| textures.meta(**id).is_none()).count())
}

#[test]
fn every_picture_of_a_page_stays_while_the_pointer_moves_over_it() {
    fn listed(_: &std::path::Path, _: &[std::path::PathBuf]) -> Vec<super::super::LoadedRecent> {
        two_of("Sky Dream")
    }
    let mut person = Person::new();
    person.panels.recents.lister = Some(listed);
    person.panels.faces = Some(super::super::faces::Faces::with_loader(Arc::new(|_, deliver| deliver(Some(egui::ColorImage::filled([32, 32], egui::Color32::RED)), false))));
    let ids: Vec<String> = (0..12).map(|i| format!("usr_00000000-0000-4000-8000-0000000000{i:02}")).collect();
    {
        let snap = Arc::make_mut(&mut person.snap);
        snap.launcher.source = Source::SignedIn { user_id: "usr_00000000-0000-4000-8000-0000000000ff".into(), name: "Tester".into() };
        snap.launcher.friends = ids
            .iter()
            .enumerate()
            .map(|(i, id)| Friend {
                id: id.clone(),
                name: format!("Friend {i}"),
                status: Status::Active,
                presence: Presence::InGame,
                whereabouts: Whereabouts::Private,
                look: Look { icon: format!("https://pictures.test/{i}.png"), ..Default::default() },
                ..Default::default()
            })
            .collect();
        snap.launcher.groups = vec![FriendGroup { id: "in-game".into(), name: String::new(), kind: GroupKind::InGame, members: ids.clone() }];
    }
    person.around = Some(Around::QuickMenu);
    let mut time = 1.0;
    let mut turn = |person: &mut Person| {
        time += 0.011;
        gpu_turn(person, time)
    };
    for _ in 0..3 {
        turn(&mut person);
    }
    let (mut blank, mut wrong) = (Vec::new(), Vec::new());
    // From All tools, whose few pictures stay kept, as he came to Socials; then the other pages that hold pictures, one after another.
    for (action, sheet) in [(Action::All, Sheet::All), (Action::Social, Sheet::Social), (Action::Pictures, Sheet::Pictures), (Action::VideoHistory, Sheet::VideoHistory)] {
        let snap = person.snap.clone();
        person.panels.act(action, &snap, &mut super::super::Pressed::default());
        // Its pictures come from other threads, in their own time.
        let (began, mut most, mut turns) = (Instant::now(), 0, 0);
        loop {
            if let Some(frame) = turn(&mut person) {
                most = most.max(pictures_of(&person, &frame).0);
            }
            turns += 1;
            let recents = &person.panels.recents;
            let came = if sheet == Sheet::Social { most >= 6 } else { turns >= 3 && recents.rx.is_none() && recents.pictures_awaited() == 0 };
            if came || began.elapsed() > Duration::from_secs(60) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        if person.panels.facts.sheet != Some(sheet) || (sheet == Sheet::Social && most < 6) {
            wrong.push(format!("{sheet:?}: {:?} shows, with {most} pictures", person.panels.facts.sheet));
        }
        let page = person.panels.all().count() - 1;
        for step in 0..18 {
            // Down the list row by row, out of it and back on it, a few turns on each.
            let at = if step < 14 || step > 15 { egui::pos2(150.0, 150.0 + (step % 14) as f32 * 26.0) } else { egui::pos2(700.0, 300.0) };
            person.panels.hover(Some((page, at)));
            for _ in 0..2 {
                if let Some(frame) = turn(&mut person) {
                    let (drawn, gone) = pictures_of(&person, &frame);
                    if gone > 0 {
                        blank.push(format!("{sheet:?}, pointed at {at:?}: {gone} of {drawn} pictures blank"));
                    }
                }
            }
        }
        person.panels.hover(None);
    }
    // What the interface still holds for nobody, before anything is said: egui asserts on it, over the words below.
    person.panels.stage.canvas.ctx().tex_manager().write().take_delta().clear();
    assert!(wrong.is_empty(), "the pages came up with their pictures: {wrong:?}");
    assert!(blank.is_empty(), "{} frames with blank pictures, first: {:?}", blank.len(), &blank[..blank.len().min(4)]);
}
