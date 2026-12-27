//! The headset's own keyboard (batch 1253) as a person uses it, turn by turn: two hands, a laser and a trigger each, on the keyboard `vr` stands under the
//! page typed in ([`super::super::vr::keyboard::Typed`]), and what is typed read where it belongs.
use super::*;
use crate::overlay::floating::space::{self, Quad};
use crate::overlay::orbit::keyboard::place::Scene;
use crate::overlay::orbit::keyboard::{self, Key, SIZE};
use crate::overlay::orbit::vr::keyboard::{Hand, Typed};
use crate::overlay::orbit::vr::sheet_plane;
use crate::overlay::worlds::panel::{Compose, Page as WorldPage, Status};
use orbiters_n4n0_core::menu::{KeyboardLayout, Page};
use orbiters_openvr::Matrix34;

/// Every field that is typed in on the menus' pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Written {
    YouTube,
    WorldSearch,
    WorldComment,
    PublicAvatars,
    SocialSearch,
    SocialMessage,
    ProblemWords,
}
use Written::*;

impl Written {
    pub(super) const ALL: [Self; 7] = [YouTube, WorldSearch, WorldComment, PublicAvatars, SocialSearch, SocialMessage, ProblemWords];

    pub(super) fn text(self, p: &Person) -> String {
        match self {
            YouTube => p.panels.stage.host.menu.query.clone(),
            WorldSearch => p.panels.stage.worlds.as_ref().unwrap().panel.query.clone(),
            WorldComment => p.panels.stage.worlds.as_ref().unwrap().draft_for_test().to_owned(),
            PublicAvatars => p.panels.avatars.query().to_owned(),
            SocialSearch => p.panels.social.search.clone(),
            SocialMessage => p.panels.social.draft.clone(),
            ProblemWords => p.panels.problem.words.clone(),
        }
    }

    /// Its page open in a headset with `text` typed, the caret after it.
    pub(super) fn open(self, text: &str) -> Person {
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
            WorldSearch | WorldComment => {
                p.panels.act(Action::Worlds, &snap, &mut out);
                let _ = p.panels.world_relay(relay());
                let w = p.panels.stage.worlds.as_mut().expect("the worlds");
                if self == WorldSearch {
                    w.panel.page = WorldPage::Typing;
                    w.panel.query = text.into();
                } else {
                    w.panel.page = WorldPage::Compose(Compose::Comment);
                    w.panel.draft = text.into();
                }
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
        assert!(p.panels.keyboard_for().is_some(), "{self:?}: its keyboard is up");
        p
    }

    pub(super) fn turn(self, p: &mut Person) {
        if matches!(self, WorldSearch | WorldComment) {
            let _ = p.panels.world_relay(relay());
        }
        p.turn();
    }
}

fn relay() -> Status {
    Status { headset: true, small: true, small_docked: true, shown: true, ..Default::default() }
}

/// Both hands at the keyboard. Each turn is as `vr` has it: where the keyboard stands, whose lasers are on it, the triggers.
#[derive(Default)]
pub(super) struct Typist {
    pub(super) typed: Typed,
    /// The key each laser is at.
    pub(super) at: [Option<Key>; 2],
    pub(super) down: [bool; 2],
    was: [bool; 2],
    /// A press that began with the trigger still VRChat's.
    game_s: [bool; 2],
}

const LAYOUT: KeyboardLayout = KeyboardLayout::Qwerty;

impl Typist {
    /// One turn. Whether something went.
    pub(super) fn turn(&mut self, p: &mut Person) -> bool {
        let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
        let plane = sheet_plane(&head, 1.0);
        let page = [Quad { transform: plane.frame, width: 704.0 * plane.unit, height: 446.0 * plane.unit }];
        let scene = Scene { head, page: &page, menus: &[], hand: None, size: 1.0 };
        self.typed.turn(p.panels.keyboard_for(), LAYOUT, Some(&scene), Default::default(), false, 0.008);
        let keys = keyboard::keys(LAYOUT, self.typed.board.signs, orbiters_i18n::language());
        let quad = self.typed.at();
        let hands = [0, 1].map(|h| {
            let ray = self.at[h].zip(quad).map(|(key, quad)| {
                let c = keys.iter().find(|(k, _)| *k == key).unwrap_or_else(|| panic!("no {key:?} on it")).1.center();
                let to = quad.point(0.0, [c.x / SIZE[0], c.y / SIZE[1]]);
                let from = [if h == 0 { -0.2 } else { 0.2 }, 1.25, 0.0];
                (from, space::unit(space::sub(to, from)).unwrap())
            });
            Hand { ray, part: None, busy: false }
        });
        let on = self.typed.aim(true, hands, |_| true);
        for h in 0..2 {
            assert!(self.at[h].is_none() || p.panels.keyboard_for().is_none() || on[h], "hand {h} is on {:?}", self.at[h]);
        }
        let fresh = self.game_s.map(|g| !g);
        let snap = p.snap.clone();
        let went = self.typed.triggers(&mut p.panels, &snap, self.down, self.was, fresh, p.now());
        self.was = self.down;
        went
    }

    /// `hand` presses `key` and lets go.
    fn tap(&mut self, p: &mut Person, into: Written, hand: usize, key: Key) {
        self.at[hand] = Some(key);
        for down in [true, false] {
            self.down[hand] = down;
            self.turn(p);
            into.turn(p);
        }
    }

    pub(super) fn let_go(&mut self, p: &mut Person) {
        self.down = [false; 2];
        self.turn(p);
    }
}

/// Each field is typed in by both hands, and nothing else is; a message and a report begin with a capital by themselves, a search does not.
#[test]
fn every_field_takes_what_both_hands_type() {
    for into in Written::ALL {
        let mut p = into.open("");
        let mut t = Typist::default();
        for (n, key) in [Key::Char('k'), Key::Char('i'), Key::Space, Key::Char('t'), Key::Char('e'), Key::Backspace].into_iter().enumerate() {
            t.tap(&mut p, into, n % 2, key);
        }
        let want = if matches!(into, SocialMessage | ProblemWords) { "Ki t" } else { "ki t" };
        assert_eq!(into.text(&p), want, "{into:?}");
        t.tap(&mut p, into, 0, Key::Left);
        t.tap(&mut p, into, 1, Key::Shift);
        t.tap(&mut p, into, 0, Key::Other);
        t.tap(&mut p, into, 1, Key::Char('é'));
        assert_eq!(into.text(&p), format!("{}Ét", &want[..3]), "{into:?}: where the caret is, on the signs' page too");
        for other in Written::ALL.into_iter().filter(|o| *o != into && !matches!(o, WorldSearch | WorldComment)) {
            assert_eq!(other.text(&p), "", "typed in {into:?}, not in {other:?}");
        }
    }
}

/// Two triggers in one turn are two letters, and one held on its key keeps nothing from the other.
#[test]
fn both_hands_press_at_once() {
    let mut p = YouTube.open("");
    let mut t = Typist::default();
    t.at = [Some(Key::Char('a')), Some(Key::Char('b'))];
    t.down = [true; 2];
    t.turn(&mut p);
    assert_eq!(YouTube.text(&p), "ab");
    // The left stays down; the right goes on.
    for c in ['c', 'd'] {
        t.down[1] = false;
        t.turn(&mut p);
        t.at[1] = Some(Key::Char(c));
        t.down[1] = true;
        t.turn(&mut p);
    }
    assert_eq!(YouTube.text(&p), "abcd");
}

/// The key is the one under the laser when the trigger went down: the hand that slides on with it down types nothing more, one that comes down with it
/// from outside types nothing, and neither does a pull that was VRChat's.
#[test]
fn a_press_is_the_key_s_it_went_down_on() {
    let mut p = YouTube.open("");
    let mut t = Typist::default();
    t.at[1] = Some(Key::Char('q'));
    t.down[1] = true;
    t.turn(&mut p);
    for c in ['w', 'e', 'r'] {
        t.at[1] = Some(Key::Char(c));
        t.turn(&mut p);
        YouTube.turn(&mut p);
    }
    assert_eq!(YouTube.text(&p), "q");
    t.let_go(&mut p);
    t.at[1] = None;
    t.down[1] = true;
    t.turn(&mut p);
    t.at[1] = Some(Key::Char('w'));
    t.turn(&mut p);
    assert_eq!(YouTube.text(&p), "q", "down before it came on it");
    t.let_go(&mut p);
    (t.game_s[1], t.down[1]) = (true, true);
    t.turn(&mut p);
    t.game_s[1] = false;
    t.turn(&mut p);
    assert_eq!(YouTube.text(&p), "q", "VRChat had that pull");
}

/// Its last key puts it away with the words kept, from every field; nothing is sent. The field pressed again brings it back.
#[test]
fn put_away_it_keeps_the_words_and_the_field_brings_it_back() {
    for into in Written::ALL {
        let mut p = into.open("kite");
        let mut t = Typist::default();
        t.tap(&mut p, into, 1, Key::Away);
        assert_eq!(p.panels.keyboard_for(), None, "{into:?}");
        assert_eq!(into.text(&p), "kite", "{into:?}");
        // A hand still where a key was types nothing.
        t.tap(&mut p, into, 0, Key::Char('x'));
        assert_eq!(into.text(&p), "kite", "{into:?}");
        for _ in 0..40 {
            into.turn(&mut p);
            assert_eq!(p.panels.keyboard_for(), None, "{into:?}: and it stays away");
        }
        let snap = p.snap.clone();
        let mut out = super::super::Pressed::default();
        match into {
            PublicAvatars => p.panels.act(Action::PublicAvatarField, &snap, &mut out),
            SocialSearch => p.panels.act(Action::SocialFind, &snap, &mut out),
            SocialMessage => p.panels.act(Action::SocialWrite, &snap, &mut out),
            ProblemWords => p.panels.act(Action::ProblemField, &snap, &mut out),
            WorldSearch | WorldComment => {
                p.press_world(crate::overlay::worlds::panel::Target::Field, &relay());
            }
            YouTube => {
                let page = orbiters_n4n0_core::menu::layout::shown(&p.panels.stage.host.menu);
                let r = page.elements.iter().find(|e| e.target == Target::Field).expect("its field").rect;
                let sheet = p.panels.all().count() - 1;
                p.panels.hover(Some((sheet, egui::pos2(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0))));
                p.turn();
                p.panels.press(&snap);
                p.turn();
                p.panels.release();
            }
        }
        into.turn(&mut p);
        assert!(p.panels.keyboard_for().is_some(), "{into:?}: back");
        assert_eq!(into.text(&p), "kite", "{into:?}");
    }
}

/// The wide key: a search is searched and the keyboard goes, to show what it found; a report's words are done; and a comment's.
#[test]
fn the_wide_key_ends_the_typing() {
    for into in [YouTube, WorldSearch, PublicAvatars, SocialSearch, ProblemWords] {
        let mut p = into.open("kite");
        let mut t = Typist::default();
        t.tap(&mut p, into, 1, Key::Enter);
        assert_eq!(p.panels.keyboard_for(), None, "{into:?}");
        assert_eq!(into.text(&p), "kite", "{into:?}");
        assert!(p.panels.facts.sheet.is_some(), "{into:?}: its page stays");
    }
}

/// The menu closed, or another page opened, and the keyboard is gone in that turn, whatever a hand holds on it.
#[test]
fn it_goes_with_the_menu_and_with_the_page() {
    for into in Written::ALL {
        for closed in [true, false] {
            let mut p = into.open("kite");
            let mut t = Typist::default();
            t.at[1] = Some(Key::Backspace);
            t.down[1] = true;
            t.turn(&mut p);
            assert_eq!(into.text(&p), "kit", "{into:?}");
            if closed {
                p.around = None;
            } else {
                let snap = p.snap.clone();
                p.panels.act(Action::Pictures, &snap, &mut super::super::Pressed::default());
            }
            p.turn();
            assert_eq!(p.panels.keyboard_for(), None, "{into:?} closed {closed}");
            t.turn(&mut p);
            assert!(t.typed.hit(1).is_none() && !p.panels.field_focused(), "{into:?} closed {closed}");
        }
    }
}

/// On a computer's screen there is none, in any field: the computer has its own.
#[test]
fn a_screen_has_none() {
    let mut p = Person::new();
    Arc::make_mut(&mut p.snap).n4n0.desktop_mode = true;
    p.around = Some(Around::QuickMenu);
    p.turns(3);
    let snap = p.snap.clone();
    for actions in [&[Action::Page(Target::YouTube)][..], &[Action::PublicAvatars, Action::PublicAvatarField], &[Action::Social, Action::SocialFind], &[Action::Problem, Action::ProblemField]] {
        for action in actions {
            p.panels.act(*action, &snap, &mut super::super::Pressed::default());
        }
        p.turns(3);
        assert!(p.panels.field_focused(), "{actions:?}");
        assert_eq!(p.panels.keyboard_for(), None, "{actions:?}");
    }
}
