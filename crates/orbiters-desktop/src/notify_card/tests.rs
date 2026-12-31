//! How the cards come, stay, make room and go, and where a press lands. Made-up people of `launcher::sample`.

use super::*;
use crate::controller::notify_sounds::Cue;
use crate::desktop_notify::{preview_notice, social_user_route, Does, NotifyKind, Person};
use egui::RawInput;
use orbiters_core::launcher::{LauncherState, Whereabouts};
use orbiters_i18n::{in_language, Language};
use orbiters_n4n0_core::watches::When;

const NOW: i64 = 1_795_000_000;
const TICK: f32 = 1.0 / 60.0;

fn id(n: u32) -> String {
    format!("usr_00000000-0000-4000-8000-{n:012}")
}

fn with(change: impl FnOnce(&mut LauncherState)) -> Snapshot {
    let mut s = Snapshot::new(Default::default());
    let mut list = orbiters_core::launcher::sample();
    change(&mut list);
    s.launcher = list.into();
    s
}

fn alert(n: u32, when: When) -> DesktopNotice {
    DesktopNotice::alert(&id(n), &format!("Friend {n}"), when, None)
}

fn plain() -> Dress {
    Dress::of(&AppearanceSettings::default(), false, false)
}

/// Cards on a canvas of their own, as the window has them.
struct Up {
    ctx: egui::Context,
    deck: Deck,
    dress: Dress,
}

impl Up {
    fn new(dress: Dress) -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        Self { ctx, deck: Deck::default(), dress }
    }

    fn draw(&mut self) {
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, CANVAS)), ..Default::default() };
        for card in &mut self.deck.cards {
            self.ctx.run_ui(input.clone(), |ui| card.paint(ui.painter(), &self.dress)).textures_delta.clear();
        }
    }

    /// `seconds` pass, drawn as the window draws them.
    fn pass(&mut self, seconds: f32) {
        self.draw();
        for _ in 0..(seconds / TICK).round() as usize {
            self.deck.step(TICK, self.dress.still);
            self.draw();
        }
    }

    fn staying(&self) -> usize {
        self.deck.cards.iter().filter(|c| !c.is_leaving()).count()
    }
}

#[test]
fn a_card_leaves_by_itself_and_waits_while_it_is_pointed_at() {
    let mut up = Up::new(plain());
    up.deck.push(alert(1, When::Online), &with(|_| {}), NOW);
    up.pass(6.0);
    assert_eq!(up.staying(), 1);
    assert!(up.deck.point(Some((0, Part::Body))));
    up.pass(12.0);
    assert_eq!(up.staying(), 1, "held for as long as it is pointed at");
    up.deck.point(None);
    up.pass(1.0);
    assert_eq!(up.staying(), 1, "and a moment more");
    up.pass(2.0);
    assert!(up.deck.is_empty(), "then gone, and nothing is left of it");
}

/// Three at most: a fourth puts the oldest away. One person's own next news, and friends whose same alert fires, share one.
#[test]
fn at_most_three_stand_and_several_friends_share_one() {
    let s = with(|_| {});
    let mut up = Up::new(plain());
    for n in 1..=5 {
        up.deck.push(alert(n, When::Online), &s, NOW);
    }
    assert_eq!(up.deck.cards.len(), 1, "five came online: one card");
    assert_eq!(up.deck.cards[0].says.title, "Friend 1, Friend 2, Friend 3 and 2 others");
    for n in 1..=4 {
        up.deck.push(DesktopNotice::new(Cue::Message, NotifyKind::Message, "Kite", "Hey", social_user_route(&id(n))).of(Person::new(id(n), "Kite")), &s, NOW);
    }
    assert_eq!(up.staying(), MAX_CARDS);
    assert!(up.deck.cards[0].is_leaving() && up.deck.cards[1].is_leaving(), "the oldest went");
    up.pass(1.0);
    assert_eq!(up.deck.cards.len(), MAX_CARDS);
    // Each above the next, none over another.
    let (feet, heights) = (up.deck.feet(false), up.deck.cards.iter().map(|c| c.plan.plate.height()).collect::<Vec<_>>());
    assert_eq!(feet[2], 0.0, "the newest at the foot");
    for i in 0..2 {
        assert!((feet[i] - feet[i + 1] - heights[i + 1] - GAP).abs() < 0.5, "{feet:?} {heights:?}");
    }
}

/// Where a press lands: the handle, the ×, the rest; the canvas around the card is nobody's, so the mouse goes through it there.
#[test]
fn each_part_is_pressed_where_it_is_drawn() {
    let mut up = Up::new(plain());
    up.deck.push(alert(1, When::Online), &with(|_| {}), NOW);
    up.pass(1.5);
    let plan = up.deck.cards[0].plan;
    let handle = plan.handle.expect("Join");
    assert!(handle.left() > plan.plate.right() && (handle.height() - plan.plate.height()).abs() < 0.1);
    assert_eq!(plan.part_at(handle.center()), Some(Part::Handle));
    assert_eq!(plan.part_at(plan.close.center()), Some(Part::Close));
    assert_eq!(plan.part_at(plan.plate.left_center() + vec2(8.0, 0.0)), Some(Part::Body));
    assert_eq!(plan.part_at(pos2((plan.plate.right() + handle.left()) * 0.5, handle.center().y)), None);
    assert_eq!(plan.part_at(pos2(4.0, 4.0)), None);
    assert_eq!(handle.right_bottom(), CANVAS.to_pos2() - vec2(PAD, PAD), "at rest in its corner");
    assert!(plan.plate.left() >= PAD && plan.plate.top() >= PAD, "its shadow is inside");
}

/// With nothing to do there is one plate, round on all sides, and no empty press; one appears when what can be done does.
#[test]
fn a_card_with_nothing_to_do_is_one_plate() {
    let mut up = Up::new(plain());
    up.deck.push(alert(6, When::Offline), &with(|_| {}), NOW);
    up.pass(1.5);
    let plan = up.deck.cards[0].plan;
    assert_eq!((plan.handle, plan.corners), (None, [CORNER; 4]));
    assert_eq!(plan.plate.right_bottom(), CANVAS.to_pos2() - vec2(PAD, PAD));

    // On the way somewhere when they came, then in a place that can be joined.
    let there = |s: &mut LauncherState| {
        let place = s.friends[0].whereabouts.clone();
        s.friends[3].whereabouts = place;
    };
    let away = with(|s| {
        s.possible.request_invite = false;
        s.friends[3].id = "usr_x".into();
    });
    let mut up = Up::new(plain());
    up.deck.push(alert(4, When::Online), &away, NOW);
    up.pass(1.0);
    assert_eq!(up.deck.cards[0].plan.handle, None);
    up.deck.follow(&with(there), NOW);
    up.pass(1.0);
    let card = &up.deck.cards[0];
    assert_eq!((card.says.handle.as_ref().unwrap().label, card.says.line.as_str()), ("Join", "Came online · Sample Lounge"));
    assert!(card.plan.handle.is_some());
    // And closes again when it is over.
    up.deck.follow(&away, NOW);
    up.pass(1.0);
    assert_eq!((up.deck.cards[0].plan.handle, up.deck.cards[0].plan.corners), (None, [CORNER; 4]));
}

/// A press that shows is what `Handle` says: nothing hidden can be pressed while it closes.
#[test]
fn a_handle_that_closes_takes_no_press() {
    let s = with(|_| {});
    let mut up = Up::new(plain());
    up.deck.push(alert(1, When::Online), &s, NOW);
    up.pass(1.0);
    up.deck.follow(&with(|s| s.friends[0].presence = orbiters_core::launcher::Presence::Offline), NOW);
    up.pass(TICK * 2.0);
    assert!(up.deck.cards[0].grip_room() > 1.0, "still closing");
    assert_eq!(up.deck.cards[0].plan.handle, None);
}

/// It comes from the edge and goes back there, over its place by a little, once. With less motion it only appears.
#[test]
fn it_slides_in_with_one_small_bounce_and_less_motion_has_none() {
    let mut up = Up::new(plain());
    up.deck.push(alert(1, When::Online), &with(|_| {}), NOW);
    up.draw();
    assert!(up.deck.cards[0].aside(false, false) > 200.0, "out of sight at first");
    let mut turns = 0;
    let (mut was, mut way, mut far) = (up.deck.cards[0].aside(false, false), -1.0f32, 0.0f32);
    for _ in 0..180 {
        up.pass(TICK);
        let at = up.deck.cards[0].aside(false, false);
        if (at - was).abs() > 0.5 && (at - was).signum() != way {
            (turns, way) = (turns + 1, (at - was).signum());
        }
        far = far.min(at);
        was = at;
    }
    assert!((-PAD..-1.0).contains(&far), "past its place by a little, as in the design that was chosen: {far}");
    assert!(turns <= 2, "{turns}");
    assert!(was.abs() < 0.1);

    let mut up = Up::new(Dress { still: true, ..plain() });
    up.deck.push(alert(1, When::Online), &with(|_| {}), NOW);
    up.draw();
    assert_eq!((up.deck.cards[0].aside(true, false), up.deck.cards[0].opacity(true, false)), (0.0, 0.0));
    up.pass(0.2);
    assert_eq!((up.deck.cards[0].aside(true, false), up.deck.cards[0].opacity(true, false)), (0.0, 1.0));
    up.pass(0.2);
    assert!(!up.deck.step(TICK, true), "and rests");
}

/// Nothing is drawn while nothing changes: the thread sleeps until the card's time is over.
#[test]
fn a_card_at_rest_asks_for_no_picture() {
    let mut up = Up::new(plain());
    up.deck.push(alert(1, When::Online), &with(|_| {}), NOW);
    up.pass(2.5);
    assert!(!up.deck.step(TICK, false) && !up.deck.cards[0].stale);
    assert!((3.0..5.0).contains(&up.deck.next()), "{}", up.deck.next());
}

/// A picture that comes late fades in over the initial; one at hand is there from the first.
#[test]
fn a_picture_that_comes_later_fades_in() {
    const URL: &str = "https://example.com/nova.png";
    let s = with(|s| s.friends[0].look.icon = URL.into());
    let mut up = Up::new(plain());
    up.deck.push(alert(1, When::Online), &s, NOW);
    let card = &mut up.deck.cards[0];
    assert_eq!(card.wants(), [(URL.to_string(), Some(id(1)))]);
    let image = || ColorImage::filled([8, 8], Color32::RED);
    card.give(&up.ctx, "https://example.com/other.png", image());
    assert!(!card.wants().is_empty(), "another's is not theirs");
    card.give(&up.ctx, URL, image());
    assert!(card.wants().is_empty() && card.age - card.seen[URL].since >= CROSS, "at hand: no fade");
    card.seen.clear();
    up.pass(1.0);
    let ctx = up.ctx.clone();
    up.deck.cards[0].give(&ctx, URL, image());
    let card = &up.deck.cards[0];
    assert!(card.stale && card.age - card.seen[URL].since < TICK);
}

/// The press' words are whole on their handle, two lines at most, in every language.
#[test]
fn a_press_fits_in_every_language() {
    let playing = with(|s| s.friends[1].whereabouts = Whereabouts::Private);
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let mut wrong = vec![];
    for language in Language::TRANSLATED.into_iter().chain([Language::En]) {
        in_language(language, || {
            let samples = Cue::ALL.into_iter().map(preview_notice).chain([alert(1, When::Online), alert(2, When::Online), alert(5, When::Online)]);
            let handles: Vec<Handle> = samples.filter_map(|n| crate::desktop_notify::handle_of(&n, &playing, NOW)).collect();
            assert!(handles.iter().any(|h| matches!(h.does, Does::Open(_))) && handles.len() >= 8);
            let mut full = ctx.run_ui(RawInput::default(), |ui| {
                for h in &handles {
                    let laid = label(ui.painter(), h);
                    if laid.elided || laid.rows.len() > 2 || label_width(&laid) > HANDLE_W.1 - 16.0 {
                        wrong.push(format!("{language:?}: {} ({} wide, {} rows)", h.label, label_width(&laid), laid.rows.len()));
                    }
                }
            });
            full.textures_delta.clear();
        });
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The words fit their canvas even at their longest, open, with three pictures and a wide press.
#[test]
fn the_longest_card_stays_in_its_canvas() {
    let long = "A very long line of words that somebody wrote ".repeat(9);
    let mut up = Up::new(plain());
    up.deck.push(DesktopNotice { sample: true, ..DesktopNotice::new(Cue::Message, NotifyKind::Message, "Somebody with a remarkably long name of their own", long, "page:Home").of(Person::new("", "Kite")) }, &with(|_| {}), NOW);
    let mut several = alert(1, When::Online);
    several.people.extend((2..=9).map(|n| Person::new(id(n), format!("Somebody with a long name {n}"))));
    up.deck.push(several, &with(|_| {}), NOW);
    for i in 0..2 {
        up.deck.point(Some((i, Part::Body)));
        up.pass(1.5);
        let plate = up.deck.cards[i].plan.plate;
        assert!(plate.left() >= 0.0 && plate.top() >= 0.0, "{plate:?}");
    }
}

/// It never takes the focus: windows that cannot be made active, and a press answered so.
#[cfg(windows)]
#[test]
fn no_card_takes_the_focus() {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_MOUSEACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT};
    for style in [host::WORDS_STYLE, host::BLUR_STYLE] {
        assert!(style.contains(WS_EX_NOACTIVATE) && style.contains(WS_EX_TOOLWINDOW));
    }
    assert!(host::BLUR_STYLE.contains(WS_EX_TRANSPARENT) && !host::WORDS_STYLE.contains(WS_EX_TRANSPARENT), "the mouse is the words'");
    // SAFETY: a message that asks for an answer and touches no window.
    let answer = unsafe { host::wnd_proc(HWND::default(), WM_MOUSEACTIVATE, WPARAM(0), LPARAM(0)) };
    assert_eq!(answer.0, MA_NOACTIVATE as isize);
}

/// Where Windows blurs nothing, or the person's surfaces are plain, a card is a plate of its own colour; the words are read on either.
#[test]
fn a_card_without_a_blur_is_a_plain_plate() {
    let glass = AppearanceSettings::default();
    let with = Dress::of(&glass, true, false);
    let without = Dress::of(&glass, false, false);
    assert!(without.tone.is_none() && without.ground == without.tokens.ink_850);
    for d in [with, without] {
        for c in [d.tokens.fg, d.tokens.fg_2] {
            assert!(look::contrast(c, d.ground) >= 4.45, "{c:?} on {:?}", d.ground);
        }
    }
}

/// In the one-colour theme nothing on a card is of another colour, the name and the dot of who is meant included.
#[test]
fn the_one_colour_theme_has_one_colour_on_a_card() {
    let look = AppearanceSettings { theme: Some(orbiters_core::appearance::WindowTheme::Retro), ..Default::default() };
    let mut up = Up::new(Dress::of(&look, true, false));
    up.deck.push(alert(1, When::Online), &with(|_| ()), NOW);
    up.pass(1.0);
    let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, CANVAS)), ..Default::default() };
    let mut full = up.ctx.run_ui(input, |ui| up.deck.cards[0].paint(ui.painter(), &up.dress));
    full.textures_delta.clear();
    let mut drawn = up.ctx.tessellate(full.shapes, 1.0);
    // (Its colour is a green: no part of it has more red or blue.)
    let others = |drawn: &[ClippedPrimitive]| {
        let of = |p: &ClippedPrimitive| match &p.primitive {
            Primitive::Mesh(m) => m.vertices.iter().filter(|v| v.color.r().max(v.color.b()) > v.color.g().saturating_add(2)).count(),
            Primitive::Callback(_) => 0,
        };
        drawn.iter().map(of).sum::<usize>()
    };
    assert!(others(&drawn) > 0, "the name has its own colour");
    up.dress.in_theme(&mut drawn);
    assert_eq!(others(&drawn), 0);
}
