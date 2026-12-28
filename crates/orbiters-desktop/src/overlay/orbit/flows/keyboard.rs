//! The headset's keyboard (batch 1253): the page's own keys while the menu is on the hand that holds it, and the keyboard that stands apart while the menu
//! stands in the room. The latter is here as a person uses it, turn by turn: two hands, a laser and a trigger each, on the keyboard `vr` stands under the
//! page typed in ([`super::super::vr::keyboard::Typed`]), and what is typed read where it belongs.
use super::*;
use crate::overlay::floating::space::{self, Quad};
use crate::overlay::orbit::keyboard::place::Scene;
use crate::overlay::orbit::keyboard::{self, Key, SIZE};
use crate::overlay::orbit::vr::keyboard::{Hand, Typed};
use crate::overlay::orbit::vr::sheet_plane;
use crate::overlay::worlds::panel::{Compose, Page as WorldPage, Status, Target as WorldTarget};
use orbiters_n4n0_core::menu::{KeyInput, KeyboardLayout, Page};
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

    /// Its page open in a headset, on a menu that stands in the room, with `text` typed, the caret after it.
    pub(super) fn open(self, text: &str) -> Person {
        let p = self.opened(text, true);
        assert!(p.panels.keyboard_for().is_some(), "{self:?}: its keyboard is up");
        p
    }

    /// The same, `stands` in the room or on the hand that holds it.
    fn opened(self, text: &str, stands: bool) -> Person {
        let mut p = Person::new();
        p.panels.set_stands(stands);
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
        p
    }

    /// Where the page's own key for `c` is, on a page that shows it.
    fn page_key(self, p: &mut Person, c: char) -> Option<(usize, egui::Pos2)> {
        let sheet = p.panels.all().count() - 1;
        match self {
            YouTube => {
                let page = orbiters_n4n0_core::menu::layout::shown(&p.panels.stage.host.menu);
                let r = page.elements.iter().find(|e| e.target == Target::Key(c)).expect("its key").rect;
                let at = (sheet, egui::pos2(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0));
                // Drawn without its keys, the page has nothing there.
                p.panels.hover(Some(at));
                let there = p.panels.takeover.as_ref().is_some_and(|t| t.hover.is_some());
                p.panels.hover(None);
                there.then_some(at)
            }
            WorldSearch | WorldComment => p.panels.stage.worlds.as_ref().unwrap().target_for_test(WorldTarget::Key(c)).map(|at| (sheet, at)),
            PublicAvatars => p.find(Action::PublicAvatarKey(c)),
            SocialSearch | SocialMessage => p.find(Action::SocialType(c)),
            ProblemWords => p.find(Action::ProblemType(c)),
        }
    }

    /// Pulls the trigger on the page's own `c`, and keeps it down.
    fn press_page_key(self, p: &mut Person, c: char) {
        let at = self.page_key(p, c).unwrap_or_else(|| panic!("{self:?}: no {c:?} on its page"));
        p.panels.hover(Some(at));
        self.turn(p);
        let snap = p.snap.clone();
        p.panels.press(&snap);
        self.turn(p);
    }

    fn let_go_of_the_page(self, p: &mut Person) {
        p.panels.release();
        self.turn(p);
        p.panels.hover(None);
        self.turn(p);
    }

    fn turns(self, p: &mut Person, n: usize) {
        for _ in 0..n {
            self.turn(p);
        }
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
    pub(super) was: [bool; 2],
    /// A press that began with the trigger still VRChat's.
    pub(super) game_s: [bool; 2],
    /// The trigger went down on the page and is still down (`vr`'s `panel_press`).
    pub(super) page_s: [bool; 2],
}

impl Typist {
    /// One turn. Whether something went.
    pub(super) fn turn(&mut self, p: &mut Person) -> bool {
        let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
        let plane = sheet_plane(&head, 1.0);
        let page = [Quad { transform: plane.frame, width: 704.0 * plane.unit, height: 446.0 * plane.unit }];
        let scene = Scene { head, page: &page, menus: &[], size: 1.0 };
        let layout = p.panels.stage.host.menu.layout;
        self.typed.turn(p.panels.keyboard_for(), layout, Some(&scene), Default::default(), false, 0.008);
        let keys = keyboard::keys(layout, self.typed.board.signs, orbiters_i18n::language());
        let quad = self.typed.at();
        let hands = [0, 1].map(|h| {
            let ray = self.at[h].zip(quad).map(|(key, quad)| {
                let c = keys.iter().find(|(k, _)| *k == key).unwrap_or_else(|| panic!("no {key:?} on it")).1.center();
                let to = quad.point(0.0, [c.x / SIZE[0], c.y / SIZE[1]]);
                let from = [if h == 0 { -0.2 } else { 0.2 }, 1.25, 0.0];
                (from, space::unit(space::sub(to, from)).unwrap())
            });
            Hand { ray, part: None, busy: self.page_s[h] }
        });
        // As `vr`: no hand is a keyboard's that is not there.
        let on = if p.panels.keyboard_for().is_some() { self.typed.aim(true, hands, |_| true) } else { [false; 2] };
        for h in 0..2 {
            assert!(self.at[h].is_none() || p.panels.keyboard_for().is_none() || on[h] || self.page_s[h], "hand {h} is on {:?}", self.at[h]);
        }
        let fresh = self.game_s.map(|g| !g);
        let snap = p.snap.clone();
        let now = p.now();
        let went = self.typed.triggers(&mut p.panels, &snap, [0, 1].map(|h| self.down[h] && on[h]), self.was, fresh, now);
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
                p.press_world(WorldTarget::Field, &relay());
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

/// On the hand that holds the menu nothing floats beside it (the owner: "it would make it hard to reach"): the keys are on the page, in every field, and type
/// there. Standing in the room the page has none, and the keyboard is up.
#[test]
fn on_a_hand_the_keys_are_the_page_s_and_in_the_room_they_stand_apart() {
    for into in Written::ALL {
        let mut p = into.opened("", false);
        assert_eq!(p.panels.keyboard_for(), None, "{into:?}: nothing beside a menu in a hand");
        assert!(p.panels.field_focused(), "{into:?}: the computer's keys go in it too");
        for c in "kit".chars() {
            into.press_page_key(&mut p, c);
            into.let_go_of_the_page(&mut p);
        }
        assert_eq!(into.text(&p).to_lowercase(), "kit", "{into:?}");
        // (one person at a time: this one goes before the next comes)
        drop(p);
        let mut p = into.open("kit");
        assert_eq!(into.page_key(&mut p, 'e'), None, "{into:?}: no keys on a page in the room");
    }
}

/// Put in the room from the hand while something is typed, and back: the other keyboard is there in that turn, with the words, the caret and the layout.
#[test]
fn the_menu_put_down_or_taken_goes_on_in_the_other_keyboard() {
    for into in Written::ALL {
        for layout in [KeyboardLayout::Qwerty, KeyboardLayout::Azerty] {
            let mut p = into.opened("kite", false);
            p.panels.stage.host.menu.layout = layout;
            if let Some(worlds) = p.panels.stage.worlds.as_mut() {
                worlds.panel.layout = layout;
            }
            let snap = p.snap.clone();
            p.panels.type_key(&KeyInput::Left, &snap);
            into.turns(&mut p, 3);
            let placed = into.page_key(&mut p, 'a');
            into.press_page_key(&mut p, 'a');
            into.let_go_of_the_page(&mut p);
            assert_eq!(into.text(&p), "kitae", "{into:?}: on the page, where the caret is");
            p.panels.set_stands(true);
            into.turn(&mut p);
            assert!(p.panels.keyboard_for().is_some(), "{into:?}: at once");
            let mut t = Typist::default();
            t.tap(&mut p, into, 1, Key::Char('b'));
            t.tap(&mut p, into, 0, Key::Left);
            assert_eq!(into.text(&p), "kitabe", "{into:?}: in the room, where the caret was");
            assert_eq!(p.panels.stage.host.menu.layout, layout);
            p.panels.set_stands(false);
            into.turn(&mut p);
            assert_eq!(p.panels.keyboard_for(), None, "{into:?}: at once");
            into.turns(&mut p, 3);
            assert_eq!(into.page_key(&mut p, 'a'), placed, "{into:?}: the same keys as before, {layout:?}");
            into.press_page_key(&mut p, 'c');
            into.let_go_of_the_page(&mut p);
            assert_eq!(into.text(&p), "kitacbe", "{into:?}: on the hand again, where the caret was");
        }
    }
}

/// A trigger down as the menu is put in the room or taken: what it pressed was typed once, it presses nothing of the other keyboard, a Backspace held ends, and
/// the next pull is one letter.
#[test]
fn a_key_held_as_the_menu_changes_is_typed_once() {
    for into in Written::ALL {
        // From the hand to the room, on a letter.
        let mut p = into.opened("kite", false);
        into.press_page_key(&mut p, 'a');
        p.panels.set_stands(true);
        let mut t = Typist { at: [None, Some(Key::Char('b'))], down: [false, true], was: [false, true], page_s: [false, true], ..Default::default() };
        for _ in 0..100 {
            t.turn(&mut p);
            into.turn(&mut p);
        }
        assert_eq!(into.text(&p), "kitea", "{into:?}: once, and nothing of the keyboard that came");
        p.panels.release();
        t.page_s[1] = false;
        t.let_go(&mut p);
        into.turn(&mut p);
        t.tap(&mut p, into, 1, Key::Char('b'));
        assert_eq!(into.text(&p), "kiteab", "{into:?}");
        // And back, on its Backspace, held long enough to go on by itself.
        t.at[1] = Some(Key::Backspace);
        t.down[1] = true;
        t.turn(&mut p);
        into.turn(&mut p);
        assert_eq!(into.text(&p), "kitea", "{into:?}");
        p.panels.set_stands(false);
        let snap = p.snap.clone();
        for _ in 0..100 {
            into.turn(&mut p);
            assert!(!t.turn(&mut p) && !p.panels.hold_backspace(&snap), "{into:?}");
        }
        assert_eq!(into.text(&p), "kitea", "{into:?}");
        assert!(!t.typed.board.holds(1), "{into:?}: it holds nothing any more");
        t.let_go(&mut p);
        into.press_page_key(&mut p, 'c');
        into.let_go_of_the_page(&mut p);
        assert_eq!(into.text(&p), "kiteac", "{into:?}");
    }
    // A Backspace of the page, held as the menu is put in the room.
    let mut p = SocialMessage.opened("kite", false);
    let at = p.find(Action::SocialBackspace);
    p.panels.hover(at);
    let snap = p.snap.clone();
    p.panels.press(&snap);
    p.panels.set_stands(true);
    for _ in 0..100 {
        SocialMessage.turn(&mut p);
        assert!(!p.panels.hold_backspace(&snap));
    }
    assert_eq!(SocialMessage.text(&p), "kit");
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
