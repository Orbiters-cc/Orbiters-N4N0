//! Backspace held on each keyboard of the overlay, turn by turn on the person's own clock (batch 1233): the iPhone's times and words
//! ([`orbiters_n4n0_core::menu::erase`]), the same on every one.
use super::*;
use crate::overlay::worlds::panel::{Compose, Page as WorldPage, Status, Target as WorldTarget};
use orbiters_n4n0_core::menu::{layout, Page};

/// 37 letters: the press takes one, 20 go by one, what is left is "bravo charlie de".
const TEXT: &str = "bravo charlie delta echo foxtrot golf"; // i18n: not shown (a test)

#[derive(Clone, Copy, Debug, PartialEq)]
enum Keyboard {
    YouTube,
    WorldComment,
    PublicAvatars,
    SocialSearch,
    SocialMessage,
    ProblemWords,
}
use Keyboard::*;

impl Keyboard {
    const ALL: [Self; 6] = [YouTube, WorldComment, PublicAvatars, SocialSearch, SocialMessage, ProblemWords];

    fn text(self, p: &Person) -> String {
        match self {
            YouTube => p.panels.stage.host.menu.query.clone(),
            WorldComment => p.panels.stage.worlds.as_ref().unwrap().draft_for_test().to_owned(),
            PublicAvatars => p.panels.avatars.query().to_owned(),
            SocialSearch => p.panels.social.search.clone(),
            SocialMessage => p.panels.social.draft.clone(),
            ProblemWords => p.panels.problem.words.clone(),
        }
    }

    /// Its page open in a headset with `text` typed, the caret after it.
    fn open(self, text: &str) -> Person {
        let mut p = Person::new();
        p.around = Some(Around::QuickMenu);
        p.turns(3);
        let snap = p.snap.clone();
        let mut out = super::super::Pressed::default();
        match self {
            YouTube => {
                p.panels.act(Action::Page(Target::YouTube), &snap, &mut out);
                p.panels.stage.host.menu.query = text.into();
                assert_eq!(p.panels.stage.host.menu.page, Page::Search);
            }
            WorldComment => {
                p.panels.act(Action::Worlds, &snap, &mut out);
                let _ = p.panels.world_relay(relay());
                let w = p.panels.stage.worlds.as_mut().expect("the worlds");
                w.panel.page = WorldPage::Compose(Compose::Comment);
                w.panel.draft = text.into();
                w.panel.dirty = true;
            }
            PublicAvatars => {
                p.panels.act(Action::PublicAvatars, &snap, &mut out);
                p.panels.avatars.set_query(text);
                p.panels.act(Action::PublicAvatarField, &snap, &mut out);
            }
            SocialSearch => {
                p.panels.act(Action::Social, &snap, &mut out);
                p.panels.act(Action::SocialFind, &snap, &mut out);
                p.panels.social.search = text.into();
            }
            SocialMessage => {
                p.panels.act(Action::Social, &snap, &mut out);
                p.panels.act(Action::SocialPick(super::super::panels::SocialKey::N4n0), &snap, &mut out);
                p.panels.act(Action::SocialWrite, &snap, &mut out);
                p.panels.social.draft = text.into();
            }
            ProblemWords => {
                p.panels.act(Action::Problem, &snap, &mut out);
                p.panels.act(Action::ProblemField, &snap, &mut out);
                p.panels.problem.words = text.into();
            }
        }
        p.on_a_clock();
        for _ in 0..4 {
            self.turn(&mut p);
        }
        assert_eq!(self.text(&p), text, "{self:?}");
        p
    }

    fn turn(self, p: &mut Person) {
        if self == WorldComment {
            let _ = p.panels.world_relay(relay());
        }
        p.turn();
    }

    /// Points at its Backspace.
    fn point(self, p: &mut Person) {
        let sheet = p.panels.all().count() - 1;
        let at = match self {
            YouTube => {
                let page = layout::shown(&p.panels.stage.host.menu);
                let r = page.elements.iter().find(|e| e.target == Target::Backspace).expect("its Backspace").rect;
                (sheet, egui::pos2(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0))
            }
            WorldComment => (sheet, p.panels.stage.worlds.as_ref().unwrap().target_for_test(WorldTarget::Backspace).expect("its Backspace")),
            PublicAvatars => p.find(Action::PublicAvatarBackspace).expect("its Backspace"),
            SocialSearch | SocialMessage => p.find(Action::SocialBackspace).expect("its Backspace"),
            ProblemWords => p.find(Action::ProblemBackspace).expect("its Backspace"),
        };
        p.panels.hover(Some(at));
        self.turn(p);
    }

    /// Presses where the pointer is; when the text next changed, in ms since the press, and how long it was then. The press's own is at 0.
    fn hold(self, p: &mut Person, ms: u64, mut each: impl FnMut(&mut Person, u64)) -> Vec<(u64, usize)> {
        let snap = p.snap.clone();
        let mut was = self.text(p).chars().count();
        let mut out = Vec::new();
        p.panels.press(&snap);
        let pressed = p.now();
        loop {
            let at = p.now().duration_since(pressed).as_millis() as u64;
            // As `vr` takes a turn: the hand's presses and let-gos, then what is held.
            each(p, at);
            let clicked = p.panels.hold_backspace(&snap);
            let len = self.text(p).chars().count();
            assert!(at == 0 || clicked == (len != was), "{self:?} at {at} ms: what goes clicks, and only that");
            if len != was {
                out.push((at, len));
                was = len;
            }
            if at >= ms {
                return out;
            }
            self.turn(p);
        }
    }
}

fn relay() -> Status {
    Status { headset: true, small: true, small_docked: true, shown: true, ..Default::default() }
}

/// The whole of it on each keyboard: a letter at the press, 20 more from 500 ms every 100, then two words every 350 until nothing is left.
#[test]
fn it_goes_as_an_iphone_s_on_every_keyboard() {
    for keyboard in Keyboard::ALL {
        let mut p = keyboard.open(TEXT);
        keyboard.point(&mut p);
        let went = keyboard.hold(&mut p, 4000, |_, _| {});
        let mut want = vec![(0, 36)];
        want.extend((0..20).map(|k| (500 + 100 * k, 35 - k as usize)));
        want.extend([(2500, "bravo ".len()), (2850, 0)]);
        assert_eq!(went.len(), want.len(), "{keyboard:?}: {went:?}");
        for (got, want) in went.iter().zip(&want) {
            assert_eq!(got.1, want.1, "{keyboard:?}: {went:?}");
            assert!(got.0 >= want.0 && got.0 < want.0 + 8, "{keyboard:?}: within a turn of {} ms: {went:?}", want.0);
        }
    }
}

/// Let go, off the key, or with nothing typed, nothing more goes: on the menu's own keyboard, on the worlds', and on one of the text fields, which share
/// one way ([`it_goes_as_an_iphone_s_on_every_keyboard`] holds the key on each).
#[test]
fn it_stops_with_the_trigger_off_the_key_and_when_nothing_is_left() {
    for keyboard in [YouTube, WorldComment, SocialMessage] {
        let mut p = keyboard.open(TEXT);
        keyboard.point(&mut p);
        let went = keyboard.hold(&mut p, 2000, |p, at| {
            if at == 720 {
                p.panels.release();
            }
        });
        assert_eq!(went.last().map(|w| w.1), Some(33), "{keyboard:?}, let go after 0, 500, 600 and 700 ms: {went:?}");
        // A new press starts from the beginning: no words, no letter before 500 ms.
        let went = keyboard.hold(&mut p, 480, |_, _| {});
        assert_eq!(went, [(0, 32)], "{keyboard:?}");
        p.panels.release();
        // The laser slips off the key, the trigger still down: over, also when it comes back.
        let went = keyboard.hold(&mut p, 2000, |p, at| {
            if at == 560 {
                p.panels.hover(None);
            }
            if at == 800 {
                keyboard.point(p);
            }
        });
        assert_eq!(went.last().map(|w| w.1), Some(30), "{keyboard:?}, off the key after 0 and 500 ms: {went:?}");
        p.panels.release();
        // (one person at a time: this one goes before the next comes)
        drop(p);
        let mut p = keyboard.open("");
        keyboard.point(&mut p);
        assert!(keyboard.hold(&mut p, 1500, |_, _| {}).is_empty(), "{keyboard:?}, nothing typed");
    }
}
