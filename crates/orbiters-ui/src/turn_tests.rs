use super::*;
use crate::looks::{Fill, Looks};
use crate::offscreen::{save_png, Offscreen};
use crate::{icons, theme, widgets};
use egui::epaint::ColorImage;
use egui::{Align2, Modifiers, PointerButton, Sense, Stroke, TextureHandle};

const PAGE: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(900.0, 520.0) };
const CARD: Rect = Rect { min: pos2(60.0, 60.0), max: pos2(340.0, 330.0) };
const OTHER: Rect = Rect { min: pos2(356.0, 60.0), max: pos2(636.0, 330.0) };
/// A small thing to press in the card's lower right corner, where a turn moves the most.
const BUTTON: Rect = Rect { min: pos2(284.0, 290.0), max: pos2(332.0, 322.0) };

fn key(i: u8) -> Id {
    Id::unique(("turn-test", i))
}

#[derive(Default)]
struct Page {
    turns: Vec<(u8, Hang)>,
    clicks: usize,
    hovered: bool,
    beside: bool,
    picture: Option<TextureHandle>,
    scroll: f32,
}

impl Page {
    fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        for (i, h) in &self.turns {
            hang(&ctx, key(*i), *h);
        }
        crate::surface::ground(ui.painter(), PAGE);
        // Under the cards, all over the page: what is pressed where no card is seen.
        self.beside = ui.interact(PAGE, Id::unique("beside"), Sense::click()).hovered();
        ui.set_clip_rect(PAGE.shrink(30.0));
        for (i, rect) in [(0, CARD), (1, OTHER)] {
            let rect = rect.translate(vec2(0.0, self.scroll));
            card(ui, key(i), rect, 18.0, |ui| {
                let p = ui.painter().clone();
                widgets::card(&p, rect, 18.0);
                let r = ui.interact(rect, key(i).with("card"), Sense::hover());
                if r.contains_pointer() {
                    crate::paint::fill_squircle(&p, rect, theme::squircle(18.0), theme::white(0.05));
                }
                let top = Rect::from_min_size(rect.min, vec2(rect.width(), 150.0)).shrink(8.0);
                if let Some(t) = &self.picture {
                    // One wider than its place, cut by it.
                    let wide = Rect::from_center_size(top.center(), vec2(top.width() + 80.0, top.height() + 30.0));
                    p.with_clip_rect(top.intersect(p.clip_rect())).image(t.id(), wide, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                let left = rect.left() + 18.0;
                widgets::text(&p, pos2(left, rect.top() + 172.0), Align2::LEFT_CENTER, &theme::Txt::new("The Great Pug", 17.0));
                widgets::text(&p, pos2(left, rect.top() + 196.0), Align2::LEFT_CENTER, &theme::Txt::new("Friends+ instance, 23 people", 12.5).color(theme::fg_3()));
                p.line_segment([pos2(left, rect.top() + 214.0), pos2(rect.right() - 18.0, rect.top() + 214.0)], Stroke::new(1.0, theme::white(0.12)));
                p.circle_filled(pos2(left + 5.0, rect.top() + 246.0), 5.0, theme::accent());
                widgets::text(&p, pos2(left + 18.0, rect.top() + 246.0), Align2::LEFT_CENTER, &theme::Txt::new("3 friends there", 12.5));
                if i == 0 {
                    let b = BUTTON.translate(vec2(0.0, self.scroll));
                    let resp = ui.interact(b, Id::unique("press"), Sense::click());
                    self.hovered = resp.hovered();
                    self.clicks += usize::from(resp.clicked());
                    p.rect(b, 9.0, if resp.hovered() { theme::accent() } else { theme::white(0.1) }, Stroke::new(1.0, theme::white(0.25)), egui::StrokeKind::Inside);
                    widgets::icon(&p, b.center(), icons::PLUS, 15.0, theme::fg());
                }
            });
        }
    }

    fn frame(&mut self, ctx: &Context, time: f64, events: Vec<Event>) -> Vec<Event> {
        let mut raw = RawInput { time: Some(time), events, screen_rect: Some(PAGE), ..Default::default() };
        raw_input(ctx, &mut raw);
        let seen = raw.events.clone();
        ctx.run_ui(raw, |ui| self.draw(ui)).textures_delta.clear();
        seen
    }
}

fn moved(p: Pos2) -> Event {
    Event::PointerMoved(p)
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn started() -> Context {
    let ctx = Context::default();
    crate::install(&ctx);
    ctx
}

fn there(hang: Hang, p: Pos2) -> Pos2 {
    Turn::of(CARD, hang).there(p)
}

const CROOKED: Hang = Hang { degrees: 6.0, push: vec2(4.0, 9.0), ..Hang::STRAIGHT };

/// Pressed where it is drawn, and at once; not where it would be if the card hung straight.
#[test]
fn a_crooked_card_is_pressed_where_it_is_seen() {
    let ctx = started();
    let mut page = Page { turns: vec![(0, CROOKED)], ..Default::default() };
    page.frame(&ctx, 0.0, vec![]);
    let seen = there(CROOKED, BUTTON.center());
    assert!((seen - BUTTON.center()).length() > 15.0, "the turn moves the button enough for this test to say something");
    // One frame with all of it, as a quick click comes.
    page.frame(&ctx, 0.02, vec![moved(seen), button(seen, true), button(seen, false)]);
    assert_eq!(page.clicks, 1, "pressed where it is seen");
    page.frame(&ctx, 0.04, vec![]);
    assert!(page.hovered && !page.beside, "and lit there");
    assert_eq!(pointer(&ctx), Some(seen), "who asks for the real pointer has it");
    // The straight button's lower right corner: the turned card shows its body there or nothing.
    let mut shown = 0;
    for x in 0..=24 {
        for y in 0..=16 {
            let p = BUTTON.min + vec2(x as f32 * 2.0, y as f32 * 2.0);
            page.frame(&ctx, 1.0, vec![moved(p)]);
            page.frame(&ctx, 1.0, vec![]);
            let on = BUTTON.contains(Turn::of(CARD, CROOKED).back(p));
            assert_eq!(page.hovered, on, "at {p:?}");
            shown += usize::from(on);
        }
    }
    assert!(shown > 20 && shown < 400, "both are among them: {shown}");
}

/// Where the straight card would be and the crooked one is not, the page is pressed; the neighbour is as ever.
#[test]
fn beside_a_crooked_card_is_the_page() {
    let ctx = started();
    let mut page = Page { turns: vec![(0, Hang { degrees: 6.0, ..Hang::STRAIGHT })], ..Default::default() };
    page.frame(&ctx, 0.0, vec![]);
    let corner = CARD.left_top() + vec2(2.0, 2.0);
    page.frame(&ctx, 0.0, vec![moved(corner)]);
    page.frame(&ctx, 0.0, vec![]);
    assert!(page.beside, "the upper left corner has moved away");
    let given = page.frame(&ctx, 0.0, vec![moved(OTHER.center())]);
    assert_eq!(given, vec![moved(OTHER.center())]);
}

/// A press stays where it was made while the card swings under it, and lets go of nothing that began elsewhere.
#[test]
fn a_press_holds_while_the_card_swings() {
    let ctx = started();
    let mut page = Page { turns: vec![(0, CROOKED)], ..Default::default() };
    page.frame(&ctx, 0.0, vec![]);
    let seen = there(CROOKED, BUTTON.center());
    page.frame(&ctx, 0.01, vec![moved(seen), button(seen, true)]);
    for i in 1..10 {
        page.turns = vec![(0, CROOKED.scaled(1.0 - 0.1 * i as f32))];
        assert_eq!(page.frame(&ctx, 0.01 + 0.016 * f64::from(i), vec![]), vec![], "nothing moved for egui either");
    }
    page.frame(&ctx, 0.2, vec![button(seen, false)]);
    assert_eq!(page.clicks, 1);
    // A drag from elsewhere goes over it as it is.
    page.turns = vec![(0, CROOKED)];
    let from = pos2(700.0, 400.0);
    page.frame(&ctx, 0.3, vec![moved(from), button(from, true)]);
    assert_eq!(page.frame(&ctx, 0.32, vec![moved(seen)]), vec![moved(seen)]);
}

/// The card turns under a pointer that rests: what is under it is lit all the same.
#[test]
fn a_resting_pointer_follows_what_comes_under_it() {
    let ctx = started();
    let mut page = Page::default();
    let seen = there(CROOKED, BUTTON.center());
    page.frame(&ctx, 0.0, vec![moved(seen)]);
    page.frame(&ctx, 0.0, vec![]);
    assert!(!page.hovered);
    page.turns = vec![(0, CROOKED)];
    for i in 0..3 {
        page.frame(&ctx, 0.02 * f64::from(i), vec![]);
    }
    assert!(page.hovered);
}

/// Nobody says any more how it hangs: it goes straight by itself, soon, and then nothing is left of it.
#[test]
fn a_card_let_go_is_straight_soon_and_costs_nothing_after() {
    let ctx = started();
    let mut page = Page { turns: vec![(0, CROOKED)], ..Default::default() };
    page.frame(&ctx, 0.0, vec![]);
    let held = |ctx: &Context| with(ctx, |w| w.hung.iter().find(|h| h.key == key(0)).map(|h| h.hang.degrees));
    page.turns.clear();
    let mut last = CROOKED.degrees;
    for i in 1..=20 {
        page.frame(&ctx, 0.02 * f64::from(i), vec![]);
        let now = held(&ctx).unwrap_or(0.0);
        assert!(now <= last && last - now < 1.5, "eased: {last} then {now}");
        last = now;
    }
    assert_eq!(held(&ctx), None);
    page.frame(&ctx, 1.0, vec![moved(BUTTON.center())]);
    let mut raw = RawInput { events: vec![moved(pos2(1.0, 1.0))], ..Default::default() };
    raw_input(&ctx, &mut raw);
    assert_eq!(raw.events, vec![moved(pos2(1.0, 1.0))]);
    assert!(with(&ctx, |w| w.hung.is_empty() && w.hand.is_none() && w.due.is_empty()));
}

/// A page left with a crooked card on it: forgotten, and the pointer is what it is.
#[test]
fn a_page_that_is_left_leaves_nothing_crooked() {
    let ctx = started();
    let mut page = Page { turns: vec![(0, CROOKED)], ..Default::default() };
    page.frame(&ctx, 0.0, vec![]);
    let seen = there(CROOKED, BUTTON.center());
    let mut last = Vec::new();
    for i in 0..5 {
        let mut raw = RawInput { time: Some(0.02 * f64::from(i)), events: vec![moved(seen)], screen_rect: Some(PAGE), ..Default::default() };
        raw_input(&ctx, &mut raw);
        last = raw.events.clone();
        ctx.run_ui(raw, |_| {}).textures_delta.clear();
    }
    assert_eq!(last, vec![moved(seen)]);
    assert!(with(&ctx, |w| w.hung.is_empty() && w.hand.is_none()));
}

fn covered(s: &Shape) -> Rect {
    match s {
        Shape::Mesh(m) => m.indices.iter().fold(Rect::NOTHING, |r, &i| r.union(Rect::from_min_max(m.vertices[i as usize].pos, m.vertices[i as usize].pos))),
        s => s.visual_bounding_rect(),
    }
}

/// A picture cut by its place in the card stays cut by that place, turned; the page's own edge stays upright.
#[test]
fn a_cut_of_the_cards_turns_with_it_and_the_pages_stays() {
    let turn = Turn { about: pos2(100.0, 100.0), angle: 0.1, push: Vec2::ZERO };
    let page = Rect::from_min_max(pos2(0.0, 0.0), pos2(500.0, 150.0));
    let place = Rect::from_min_max(pos2(50.0, 50.0), pos2(150.0, 150.0));
    let mut s = ClippedShape::new(place, Shape::rect_filled(Rect::from_min_max(pos2(20.0, 60.0), pos2(180.0, 190.0)), 0.0, Color32::WHITE));
    turned(&mut s, &turn, page, 1.0, TessellationOptions::default());
    assert_eq!(s.clip_rect, page, "only the page cuts upright");
    let Shape::Mesh(m) = &s.shape else { panic!("cut into triangles") };
    for v in m.indices.iter().map(|&i| m.vertices[i as usize]) {
        let p = turn.back(v.pos);
        assert!(p.x > 49.4 && p.x < 150.6, "inside its place: {p:?}");
    }
    assert!(covered(&s.shape).bottom() > 180.0, "below, the page's edge cuts it, not the card's");
    // What nothing is cut of keeps its shape, corners and all.
    let mut s = ClippedShape::new(page, Shape::rect_filled(Rect::from_min_max(pos2(60.0, 60.0), pos2(90.0, 90.0)), 6.0, Color32::WHITE));
    turned(&mut s, &turn, page, 1.0, TessellationOptions::default());
    assert!(matches!(&s.shape, Shape::Rect(r) if (r.angle - 0.1).abs() < 1e-6));
}

/// The pictures looked at: `ORBITERS_TURN_OUT` names the folder.
#[test]
fn crooked_cards_are_drawn_whole() {
    let mut gpu = match Offscreen::new() {
        Ok(gpu) => gpu,
        Err(e) => return eprintln!("no GPU: skipped ({e})"),
    };
    let ctx = started();
    crate::surface::set_textures(&ctx, gpu.textures());
    let squares = ColorImage::new([64, 40], (0..64 * 40).map(|i| { let (x, y) = (i % 64, i / 64); Color32::from_rgb(60 + 3 * x as u8, 90 + 4 * y as u8, if (x / 8 + y / 8) % 2 == 0 { 190 } else { 90 }) }).collect());
    let picture = ctx.load_texture("squares", squares, egui::TextureOptions::LINEAR);
    let out = std::env::var("ORBITERS_TURN_OUT").ok();
    for (name, elements) in [("plain", Fill::Transparent), ("glass", Fill::Glass)] {
        let looks = Looks { elements, frames: elements, ..Looks::ORBITERS };
        let mut shot = |turns: Vec<(u8, Hang)>, scroll: f32, what: &str| {
            let mut page = Page { turns, picture: Some(picture.clone()), scroll, ..Default::default() };
            let mut image = None;
            straighten(&ctx);
            for _ in 0..3 {
                let input = RawInput { screen_rect: Some(PAGE), ..Default::default() };
                image = crate::looks::with(looks, || {
                    gpu.frame(&ctx, input, |ui| {
                        let sky = |t: f32| Color32::from_rgb((30.0 + 60.0 * t) as u8, 34, (80.0 - 30.0 * t) as u8);
                        (0..90).for_each(|i| { ui.painter().rect_filled(Rect::from_min_size(pos2(i as f32 * 10.0, 0.0), vec2(10.0, 520.0)), 0.0, sky(i as f32 / 90.0)); });
                        page.draw(ui);
                    }, true)
                }).expect("a frame");
            }
            let image = image.expect("its picture");
            if let Some(out) = &out {
                save_png(&std::path::Path::new(out).join(format!("turn-{name}-{what}.png")), &image).unwrap();
            }
            image
        };
        let straight = shot(vec![], 0.0, "0");
        let crooked = shot(vec![(0, Hang { degrees: 6.0, ..Hang::STRAIGHT }), (1, Hang { degrees: -4.0, push: vec2(0.0, 6.0), ..Hang::STRAIGHT })], 0.0, "1");
        shot(vec![(0, Hang { degrees: 6.0, ..Hang::STRAIGHT }), (1, Hang { degrees: -4.0, push: vec2(0.0, 6.0), ..Hang::STRAIGHT })], 240.0, "2-scrolled");
        shot(vec![(0, Hang { degrees: 6.0, dust: 1.0, ..Hang::STRAIGHT }), (1, Hang { degrees: -4.0, dust: 0.3, shine: 0.45, ..Hang::STRAIGHT })], 0.0, "3-dust");
        // Every place of the straight card is found again where the turn puts it (away from edges, where one pixel is another).
        let turn = Turn::of(CARD, Hang { degrees: 6.0, ..Hang::STRAIGHT });
        let at = |i: &ColorImage, p: Pos2| i.pixels[p.x.round() as usize + p.y.round() as usize * i.size[0]];
        let near = |a: Color32, b: Color32| a.to_array().iter().zip(b.to_array()).all(|(a, b)| a.abs_diff(b) <= 28);
        let (mut all, mut same) = (0, 0);
        for x in 0..26 {
            for y in 0..25 {
                let p = CARD.min + vec2(15.0 + 10.0 * x as f32, 15.0 + 10.0 * y as f32);
                all += 1;
                same += usize::from(near(at(&straight, p), at(&crooked, turn.there(p))));
            }
        }
        assert!(same * 100 >= all * 88, "{name}: {same} of {all}");
    }
}
