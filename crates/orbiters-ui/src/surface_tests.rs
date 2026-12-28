use super::*;
use crate::looks::Looks;
use crate::offscreen::Offscreen;
use egui::epaint::ColorImage;
use std::sync::atomic::{AtomicUsize, Ordering};

const SIZE: Vec2 = vec2(900.0, 640.0);
const CARD: Rect = Rect { min: pos2(100.0, 100.0), max: pos2(500.0, 300.0) };

fn of(elements: Fill, frames: Fill) -> Looks {
    Looks { elements, frames, ..Looks::ORBITERS }
}

fn started() -> Option<(Offscreen, Context)> {
    let mut gpu = Offscreen::new().map_err(|e| eprintln!("no GPU: skipped ({e})")).ok()?;
    let ctx = Context::default();
    crate::install(&ctx);
    set_textures(&ctx, gpu.textures());
    glass::at_once(&mut gpu.textures().write().callback_resources);
    // (egui's own texture is the renderer's from the first frame on.)
    frame(&mut gpu, &ctx, of(Fill::Transparent, Fill::Transparent), &colour(Color32::BLACK), &|_| {});
    Some((gpu, ctx))
}

/// One frame: `under` is the window's background, then `page`.
fn frame(gpu: &mut Offscreen, ctx: &Context, looks: Looks, under: &dyn Fn(&Painter), page: &dyn Fn(&Painter)) -> ColorImage {
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), ..Default::default() };
    let ui = |ui: &mut egui::Ui| {
        under(ui.painter());
        ground(ui.painter(), ui.max_rect());
        page(ui.painter());
    };
    looks::with(looks, || gpu.frame(ctx, input, ui, true)).expect("a frame").expect("its picture")
}

fn colour(c: Color32) -> impl Fn(&Painter) {
    move |p: &Painter| {
        p.rect_filled(p.clip_rect(), 0.0, c);
    }
}

fn at(i: &ColorImage, p: Pos2) -> Color32 {
    i.pixels[p.x as usize + p.y as usize * SIZE.x as usize]
}

/// The friends list is always there: a still background is copied once however many surfaces show it, nothing asks for a
/// frame, another background is one more copy, and nothing is held once nothing shows it.
#[test]
fn a_still_background_is_copied_once_for_all_and_given_back() {
    let Some((mut gpu, ctx)) = started() else { return };
    let textures = gpu.textures().clone();
    let page = |p: &Painter| {
        pane(p, CARD, 18.0, theme::ink_900());
        (0..20).for_each(|i| crate::widgets::frame(p, Rect::from_min_size(pos2(550.0, 20.0 + 30.0 * i as f32), vec2(200.0, 26.0)), 8.0, theme::surface()));
    };
    let looks = of(Fill::Glass, Fill::Glass);
    let red = frame(&mut gpu, &ctx, looks, &colour(Color32::RED), &page);
    let seen = |i: &ColorImage| [at(i, CARD.center()), at(i, pos2(650.0, 33.0))];
    assert!(seen(&red).iter().all(|c| c.r() > c.b() + 20), "in the first frame: {:?}", seen(&red));
    let settled = frame(&mut gpu, &ctx, looks, &colour(Color32::RED), &page);
    let asked = Arc::new(AtomicUsize::new(0));
    let a = asked.clone();
    ctx.set_request_repaint_callback(move |_| {
        a.fetch_add(1, Ordering::Relaxed);
    });
    let one = glass::made(&textures);
    for _ in 0..4 {
        assert!(frame(&mut gpu, &ctx, looks, &colour(Color32::RED), &page) == settled);
    }
    assert_eq!((glass::made(&textures), asked.load(Ordering::Relaxed)), (one, 0), "still");
    let blue = (0..4).map(|_| frame(&mut gpu, &ctx, looks, &colour(Color32::BLUE), &page)).last().expect("frames");
    assert!(seen(&blue).iter().all(|c| c.b() > c.r() + 20), "{:?}", seen(&blue));
    assert_eq!(glass::made(&textures), one + 1, "one copy for all of them");
    for _ in 0..FORGET_AFTER + 2 {
        frame(&mut gpu, &ctx, of(Fill::Transparent, Fill::Transparent), &colour(Color32::BLUE), &page);
    }
    assert_eq!(backdrop::count(&textures), 0);
    assert!(with(&ctx, |s| s.held.is_none()));
}

/// Whatever lies behind, words on a frame or an element that lets it through are at AA: nothing of it is brighter than what
/// their colours are chosen for; and nothing at all comes through a plain one.
#[test]
fn words_are_readable_on_every_surface_over_the_brightest_backgrounds() {
    let Some((mut gpu, ctx)) = started() else { return };
    let page = |p: &Painter| {
        pane(p, CARD, 18.0, theme::ink_900());
        crate::widgets::card(p, CARD.translate(vec2(0.0, 250.0)), 18.0);
    };
    for corners in Corners::ALL {
        for fill in [Fill::Plain, Fill::Translucent, Fill::Glass] {
            let looks = Looks { corners, ..of(fill, fill) };
            for under in [Color32::WHITE, Color32::YELLOW, Color32::from_rgb(0, 255, 255)] {
                // (Taken up a little later than it changes.)
                let picture = (0..4).map(|_| frame(&mut gpu, &ctx, looks, &colour(under), &page)).last().expect("frames");
                for rect in [CARD, CARD.translate(vec2(0.0, 250.0))] {
                    let inner = rect.shrink(20.0);
                    let most = (0..200).map(|i| at(&picture, inner.lerp_inside(vec2((i % 20) as f32 / 19.5, (i / 20) as f32 / 9.5)))).max_by(|a, b| look::luminance(*a).total_cmp(&look::luminance(*b))).expect("points");
                    let tokens = theme::tokens().over(Material::PANEL.ground());
                    for word in [tokens.fg, tokens.fg_2, tokens.fg_3, tokens.accent] {
                        assert!(look::contrast(word, most) >= look::AA, "{word:?} on {most:?}, {looks:?} over {under:?}");
                    }
                    if fill == Fill::Plain {
                        assert!(most.r().max(most.g()).max(most.b()) < 0x24, "{most:?} through a plain one, over {under:?}");
                    } else {
                        assert!(most.g() > 0x24, "{most:?}: {under:?} comes through {looks:?}");
                    }
                }
            }
        }
    }
}

fn drawn(looks: Looks, page: &dyn Fn(&Painter)) -> Vec<Shape> {
    let ctx = Context::default();
    crate::install(&ctx);
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = looks::with(looks, || ctx.run_ui(input, |ui| page(ui.painter())));
    out.textures_delta.clear();
    out.shapes.into_iter().map(|s| s.shape).filter(|s| *s != Shape::Noop).collect()
}

/// What is an element is told by its colour and what it lies on: as ever nothing changes; a button on a card stays lighter
/// than it; a mark on a picture, a colour that means something, and what opens over the page stay.
#[test]
fn elements_are_found_and_nothing_else_is_changed() {
    let page = |p: &Painter| {
        crate::widgets::card(p, CARD, 18.0);
        p.rect_filled(CARD.shrink(60.0), theme::radius(12.0), theme::control());
        p.rect_filled(Rect::from_min_size(pos2(600.0, 20.0), vec2(120.0, 40.0)), theme::radius(20.0), theme::accent());
        let picture = Rect::from_min_size(pos2(600.0, 100.0), vec2(200.0, 200.0));
        p.add(RectShape::filled(picture, theme::radius(12.0), Color32::WHITE).with_texture(TextureId::User(7), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        p.rect_filled(picture.shrink(60.0), theme::radius(8.0), theme::white(0.1));
    };
    let usual = drawn(of(Fill::Transparent, Fill::Glass), &page);
    let plain = drawn(of(Fill::Plain, Fill::Glass), &page);
    assert_eq!(usual.len(), plain.len());
    let changed: Vec<usize> = (0..usual.len()).filter(|i| usual[*i] != plain[*i]).collect();
    assert_eq!(changed, [0, 1], "the card and the button on it");
    let middle = |s: &Shape| match s {
        Shape::Mesh(m) => m.vertices[0].color,
        s => panic!("{s:?}"),
    };
    let (card, button) = (middle(&plain[0]), middle(&plain[1]));
    assert!(card.a() == 255 && button.a() == 255 && button.g() > card.g() + 8, "{card:?}, {button:?}");
}

/// A block that has some of the accent (what starts a flow) keeps it on a card, whatever elements are made of; and nothing shines
/// through a bar that lies over blocks.
#[test]
fn a_tinted_block_keeps_its_hue_and_a_bar_over_blocks_hides_them() {
    let block = Rect::from_min_size(CARD.min + vec2(20.0, 20.0), vec2(200.0, 40.0));
    let start = theme::mix(theme::ink_800(), theme::accent(), 0.085);
    let bar = theme::alpha(theme::ink_800(), 0.9);
    let page = |p: &Painter| {
        crate::widgets::card(p, CARD, 18.0);
        p.rect_filled(block, theme::radius(12.0), start);
        p.rect_filled(block.translate(vec2(0.0, 50.0)), theme::radius(12.0), theme::ink_800());
        cover(p, block.translate(vec2(30.0, 25.0)), 12.0, bar);
    };
    let middle = |s: &Shape| match s {
        Shape::Mesh(m) => m.vertices[0].color,
        Shape::Rect(r) => r.fill,
        s => panic!("{s:?}"),
    };
    assert_eq!(middle(drawn(of(Fill::Transparent, Fill::Glass), &page).last().expect("the bar")), bar, "as ever");
    for fill in [Fill::Plain, Fill::Translucent, Fill::Glass] {
        let shapes = drawn(of(fill, Fill::Glass), &page);
        let [tinted, grey, over] = [1, 2, 3].map(|i| middle(&shapes[i]));
        let green = |c: Color32| i32::from(c.g()) - i32::from(c.r());
        assert!(green(tinted) >= green(grey) + 8, "{fill:?}: {tinted:?}, {grey:?}");
        assert_eq!(over.a(), 255, "{fill:?}");
    }
}

/// The friends list and a window over the page are each a copy of their own in one frame, and the window's device times them: not
/// one frame is refused by the GPU's validation (a refused frame is not drawn at all; the pictures' device has no clock). When the
/// timer's own buffers are refused, the timer gives up and the glass is drawn as before.
#[test]
fn a_window_over_the_friends_list_is_drawn_in_every_frame_with_the_gpus_clock() {
    for adapter in Offscreen::every_window_gpu() {
        let name = adapter.get_info().name;
        let mut gpu = Offscreen::timed(adapter).expect("a device");
        let clock = gpu.device().features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let refused = Arc::new(egui::mutex::Mutex::new(Vec::new()));
        let r = refused.clone();
        gpu.device().on_uncaptured_error(Arc::new(move |e| r.lock().push(e.to_string())));
        let ctx = Context::default();
        crate::install(&ctx);
        set_textures(&ctx, gpu.textures());
        let textures = gpu.textures().clone();
        let timer = |of: &dyn Fn(&mut crate::meter::Meter) -> bool| textures.write().callback_resources.get_mut::<BackdropResources>().is_some_and(|r| of(&mut r.meter));
        let mut draw = |i: u8| {
            let page = |p: &Painter| {
                pane(p, CARD, 18.0, theme::ink_900());
                if i > 1 {
                    crate::front::layer(p.ctx(), egui::LayerId::new(egui::Order::Foreground, Id::unique("test-window")), true);
                    let over = p.clone().with_layer_id(egui::LayerId::new(egui::Order::Foreground, Id::unique("test-window")));
                    glass::panel(&over, Id::unique("test-window"), p.clip_rect(), CARD.translate(vec2(150.0, 120.0)), 24.0, 1.0);
                }
            };
            frame(&mut gpu, &ctx, of(Fill::Transparent, Fill::Glass), &colour(Color32::from_gray(40 + 10 * i)), &page)
        };
        (0..12).for_each(|i| drop(draw(i)));
        assert!(refused.lock().is_empty(), "{name}: {:?}", refused.lock());
        assert!(!clock || glass::took(&textures).is_some(), "{name}: nothing was timed");
        let made = glass::made(&textures);
        timer(&|m| {
            m.lose();
            true
        });
        (12..20).for_each(|i| drop(draw(i)));
        assert!(refused.lock().is_empty(), "{name}, the timer lost: {:?}", refused.lock());
        assert!(timer(&|m| m.gave_up()) && glass::made(&textures) >= made + 8, "{name}: drawn on without it");
    }
}

/// What scrolls under a page's heading is blurred there in the look it has below it: no edge where the band ends.
#[test]
fn a_card_under_a_band_is_of_what_it_is_beside_it() {
    let Some((mut gpu, ctx)) = started() else { return };
    let textures = gpu.textures().clone();
    let band = Rect::from_min_max(Pos2::ZERO, pos2(SIZE.x, 180.0));
    for elements in [Fill::Transparent, Fill::Plain, Fill::Translucent, Fill::Glass] {
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), ..Default::default() };
        let mut ui = |ui: &mut egui::Ui| {
            colour(Color32::from_rgb(120, 60, 90))(ui.painter());
            ground(ui.painter(), ui.max_rect());
            let from = crate::blur::next_shape(ui);
            crate::widgets::frame(ui.painter(), CARD, 18.0, theme::surface());
            crate::blur::under(ui, Id::unique("test-band"), &textures, from, band);
        };
        let picture = looks::with(of(elements, Fill::Glass), || {
            gpu.frame(&ctx, input(), &mut ui, false).expect("a frame");
            gpu.frame(&ctx, input(), &mut ui, true).expect("a frame").expect("its picture")
        });
        let [above, below] = [177.0, 183.0].map(|y| at(&picture, pos2(CARD.center().x, y)));
        let apart = (0..3).map(|i| above[i].abs_diff(below[i])).max().unwrap_or(0);
        assert!(apart <= 4, "{elements:?}: {above:?} in the band, {below:?} under it");
    }
}

/// What scrolls under a page's fixed head shows through the controls on it as it does through the head beside them, in the frame it is
/// there: never a frame late, and never brighter than what words are read on. A plain control hides it; one that lies on the page's
/// cards, below the head, is as it is without one.
#[test]
fn what_scrolls_under_a_head_shows_through_its_controls_at_once() {
    let Some((mut gpu, ctx)) = started() else { return };
    let textures = gpu.textures().clone();
    let picture = ctx.load_texture("test-picture", ColorImage::filled([4, 4], Color32::from_rgb(40, 200, 120)), egui::TextureOptions::LINEAR);
    let band = Rect::from_min_max(Pos2::ZERO, pos2(SIZE.x, 180.0));
    // A search field, a slider's ground, a switch of two (one of our own drawing, two of egui's), a round button.
    let field = Rect::from_min_size(pos2(120.0, 60.0), vec2(220.0, 40.0));
    let slider = Rect::from_min_size(pos2(400.0, 60.0), vec2(120.0, 40.0));
    let switch = Rect::from_min_size(pos2(560.0, 60.0), vec2(90.0, 40.0));
    let round = Rect::from_center_size(pos2(720.0, 80.0), vec2(40.0, 40.0));
    let all = [("field", field), ("slider", slider), ("switch", switch), ("round button", round)];
    let button = |card: Rect| Rect::from_min_size(card.min + vec2(20.0, 200.0), vec2(160.0, 40.0));
    let cards = |scrolled: f32| [200.0, 760.0].map(|y| Rect::from_min_size(pos2(60.0, y - scrolled), vec2(830.0, 260.0)));
    let mut shot = |elements: Fill, scrolled: f32, head: bool| {
        let ui = |ui: &mut egui::Ui| {
            colour(Color32::from_rgb(120, 60, 90))(ui.painter());
            ground(ui.painter(), ui.max_rect());
            let from = crate::blur::next_shape(ui);
            let p = ui.painter();
            for card in cards(scrolled) {
                crate::widgets::frame(p, card, 18.0, theme::surface());
                p.rect_filled(button(card), theme::radius(12.0), theme::white(0.05));
            }
            let image = Rect::from_min_size(pos2(60.0, 480.0 - scrolled), vec2(830.0, 260.0));
            p.image(picture.id(), image, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            if head {
                crate::blur::under(ui, Id::unique("test-band"), &textures, from, band);
                let p = ui.painter();
                crate::widgets::frame(p, field, 12.0, theme::surface());
                p.rect_filled(slider, theme::radius(12.0), theme::white(0.05));
                p.rect_filled(switch, theme::radius(12.0), theme::ink_800());
                p.circle_filled(round.center(), 20.0, theme::surface());
            }
        };
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), ..Default::default() };
        looks::with(of(elements, Fill::Glass), || gpu.frame(&ctx, input, ui, true)).expect("a frame").expect("its picture")
    };
    let apart = |a: Color32, b: Color32| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
    for elements in [Fill::Plain, Fill::Translucent, Fill::Glass] {
        (0..3).for_each(|_| drop(shot(elements, 0.0, true)));
        let rest = shot(elements, 0.0, true);
        // The picture under the controls, half a card, the second card, nothing again.
        for scrolled in [440.0, 380.0, 720.0, 0.0] {
            let first = shot(elements, scrolled, true);
            shot(elements, scrolled, true);
            let settled = shot(elements, scrolled, true);
            for x in (70..890).step_by(20) {
                for y in (8..176).step_by(12) {
                    let p = pos2(x as f32, y as f32);
                    let off = apart(at(&first, p), at(&settled, p));
                    assert!(off <= 2, "{elements:?}, {scrolled} down: {:?} at {p:?} in its first frame, then {:?}", at(&first, p), at(&settled, p));
                }
            }
            for (name, control) in all {
                let c = control.center();
                let (now, was) = (at(&settled, c), at(&rest, c));
                if elements == Fill::Plain {
                    assert!(apart(now, was) <= 2, "{scrolled} down: the plain {name} is {now:?}, at rest {was:?}");
                } else {
                    let ground = glass::material().ground();
                    assert!(look::luminance(now) <= look::luminance(ground) + 0.02, "{elements:?}: {now:?} on the {name}, words are for {ground:?}");
                    if scrolled == 440.0 {
                        assert!(now.g() > was.g() + 12 && now.g() > now.r(), "{elements:?}: the picture under the {name}: {now:?}, at rest {was:?}");
                    }
                }
            }
            let bare = shot(elements, scrolled, false);
            for button in cards(scrolled).map(button).into_iter().filter(|b| b.top() > band.bottom() && b.bottom() < SIZE.y) {
                assert_eq!(at(&settled, button.center()), at(&bare, button.center()), "{elements:?}, {scrolled} down: on a card at {button:?}");
            }
        }
    }
}

/// Stripes: what is not blurred shows them.
fn stripes(p: &Painter) {
    p.rect_filled(p.clip_rect(), 0.0, Color32::BLACK);
    for i in 0..75 {
        p.rect_filled(Rect::from_min_size(pos2(12.0 * i as f32, 0.0), vec2(6.0, SIZE.y)), 0.0, Color32::from_rgb(255, 120, 170));
    }
}

/// Everything of a page that lets its background through blurs it, whatever it looks like: a notice in the colour of a warning or of an
/// error, a round button, a count beside a name, a control that cannot be used now, one that is chosen.
#[test]
fn nothing_of_a_page_is_transparent_beside_the_rest() {
    let Some((mut gpu, ctx)) = started() else { return };
    let r = |i: usize, w: f32, h: f32| Rect::from_min_size(pos2(60.0, 20.0 + 70.0 * i as f32), vec2(w, h));
    let all: [(&str, Rect, &dyn Fn(&Painter, Rect)); 8] = [
        ("a card", r(0, 300.0, 50.0), &|p, r| crate::widgets::card(p, r, 14.0)),
        ("a warning", r(1, 300.0, 50.0), &|p, r| crate::widgets::frame(p, r, 14.0, theme::alpha(theme::WARN, 0.08))),
        ("an error", r(2, 300.0, 50.0), &|p, r| {
            p.rect_filled(r, theme::radius(14.0), theme::alpha(theme::DANGER, 0.12));
        }),
        ("a chosen chip", r(3, 160.0, 34.0), &|p, r| {
            p.rect_filled(r, theme::radius(17.0), theme::alpha(theme::accent(), 0.16));
        }),
        ("a round button", r(4, 40.0, 40.0), &|p, r| {
            p.circle_filled(r.center(), 20.0, theme::surface());
        }),
        ("a count", r(5, 44.0, 20.0), &|p, r| {
            p.rect_filled(r, theme::radius(10.0), theme::white(0.08));
        }),
        ("a tile that is off", r(6, 200.0, 60.0), &|p, r| {
            let mut p = p.clone();
            p.multiply_opacity(0.5);
            crate::widgets::frame(&p, r, 14.0, theme::surface());
        }),
        ("a field", r(7, 200.0, 40.0), &|p, r| {
            p.rect_filled(r, theme::radius(12.0), theme::control());
        }),
    ];
    let page = |p: &Painter| all.iter().for_each(|(_, r, draw)| draw(p, *r));
    let mut spread = |fill: Fill| {
        left_as_they_are();
        let picture = (0..4).map(|_| frame(&mut gpu, &ctx, of(fill, Fill::Glass), &stripes, &page)).last().expect("frames");
        let left = left_as_they_are();
        assert!(fill == Fill::Transparent || left.is_empty(), "{fill:?}: {left:?}");
        all.map(|(name, r, _)| {
            let row: Vec<u8> = (-13..13).map(|x| at(&picture, r.center() + vec2(x as f32, 0.0)).r()).collect();
            (name, row.iter().max().unwrap_or(&0) - row.iter().min().unwrap_or(&0))
        })
    };
    for (name, s) in spread(Fill::Transparent) {
        assert!(s > 14, "{name}: the stripes are seen through it where nothing is blurred ({s})");
    }
    for fill in [Fill::Plain, Fill::Translucent, Fill::Glass] {
        for (name, s) in spread(fill) {
            assert!(s <= 6, "{fill:?}: the stripes are {s} apart in {name}");
        }
    }
}

/// A status's dot and the ring that goes out from it are lights, not surfaces: as ever, whatever elements are made of.
#[test]
fn a_status_dot_stays_a_light() {
    let page = |p: &Painter| {
        for r in [5.0, 8.0, 10.0] {
            p.circle_filled(pos2(40.0, 60.0), r, theme::alpha(theme::accent(), 0.3));
        }
    };
    let usual = drawn(of(Fill::Transparent, Fill::Glass), &page);
    for fill in [Fill::Plain, Fill::Translucent, Fill::Glass] {
        assert_eq!(drawn(of(fill, Fill::Glass), &page), usual, "{fill:?}");
    }
}

/// A picture that fills a card's upper half has the card's line around it as the lower half has.
#[test]
fn the_line_around_a_card_goes_over_its_picture() {
    let Some((mut gpu, ctx)) = started() else { return };
    let picture = ctx.load_texture("test-cover", ColorImage::filled([4, 4], Color32::from_rgb(60, 60, 60)), egui::TextureOptions::LINEAR);
    let cover = CARD.with_max_y(200.0);
    let page = |p: &Painter| {
        crate::widgets::card(p, CARD, 18.0);
        crate::paint::squircle_texture(p, cover, [theme::squircle(18.0), theme::squircle(18.0), 0.0, 0.0], picture.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    };
    let picture = (0..3).map(|_| frame(&mut gpu, &ctx, of(Fill::Glass, Fill::Glass), &colour(Color32::from_rgb(120, 60, 90)), &page)).last().expect("frames");
    let inside = at(&picture, pos2(CARD.left() + 40.0, 170.0));
    let brightest = |y: f32| (0..3).map(|x| at(&picture, pos2(CARD.left() + x as f32, y)).g()).max().unwrap_or(0);
    assert!(brightest(170.0) > inside.g() + 8, "{} at the picture's side, {inside:?} in it", brightest(170.0));
    let across = (0..3).map(|y| at(&picture, pos2(CARD.center().x, CARD.top() + y as f32)).g()).max().unwrap_or(0);
    assert!(across > inside.g() + 8, "{across} at the picture's top, {inside:?} in it");
}

/// Glass can be tuned to anything: words stay at AA on it over the brightest backgrounds.
#[test]
fn words_are_readable_on_glass_however_it_is_tuned() {
    let Some((mut gpu, ctx)) = started() else { return };
    let page = |p: &Painter| {
        pane(p, CARD, 18.0, theme::ink_900());
        crate::widgets::card(p, CARD.translate(vec2(0.0, 250.0)), 18.0);
    };
    let (none, much) = (glass::Tuning { blur: 0.2, bend: 0.0, light: 0.0, tint: 0.0, colour: 0.0 }, glass::Tuning { blur: 1.5, bend: 2.0, light: 2.0, tint: 2.0, colour: 2.0 });
    for tuning in [none, much, glass::Tuning { tint: 0.0, ..much }, glass::Tuning { colour: 2.0, ..none }] {
        glass::OF_A_TEST.set(Some(tuning));
        for under in [Color32::WHITE, Color32::YELLOW, Color32::from_rgb(0, 255, 255)] {
            let picture = (0..4).map(|_| frame(&mut gpu, &ctx, of(Fill::Glass, Fill::Glass), &colour(under), &page)).last().expect("frames");
            for rect in [CARD, CARD.translate(vec2(0.0, 250.0))] {
                let tokens = theme::tokens().over(Material::PANEL.ground());
                for i in 0..60 {
                    let c = at(&picture, rect.shrink(20.0).lerp_inside(vec2((i % 10) as f32 / 9.5, (i / 10) as f32 / 5.5)));
                    for word in [tokens.fg, tokens.fg_2, tokens.fg_3, tokens.accent] {
                        assert!(look::contrast(word, c) >= look::AA, "{word:?} on {c:?} over {under:?}, {tuning:?}");
                    }
                }
            }
        }
    }
    glass::OF_A_TEST.set(None);
}

/// What is seen of `c`, as a window hands it over (its parts multiplied by its alpha already), over a desktop of `desktop`.
fn seen(c: Color32, desktop: u8) -> Color32 {
    let raw = c.to_srgba_unmultiplied();
    let [r, g, b] = [0, 1, 2].map(|i| (f32::from(raw[i]) + f32::from(desktop) * (1.0 - f32::from(c.a()) / 255.0)).round().min(255.0) as u8);
    Color32::from_rgb(r, g, b)
}

/// A page in a window the desktop is seen through: its ground, `darker` as in Settings.
fn over_the_desktop(darker: f32) -> crate::see_through::Ground {
    let ground = crate::see_through::Ground::of(&theme::tokens(), darker);
    crate::see_through::OF_A_TEST.set(Some(ground));
    ground
}

/// There a surface is its own colour over the page's ground: lighter than a black desktop's, never so light over a white one that words would be
/// lost, and the desktop is still seen in it.
#[test]
fn words_are_readable_where_the_desktop_is_behind_the_window() {
    over_the_desktop(0.0);
    let Some((mut gpu, ctx)) = started() else { return };
    let page = |p: &Painter| {
        pane(p, CARD, 18.0, theme::ink_900());
        crate::widgets::card(p, CARD.translate(vec2(0.0, 250.0)), 18.0);
    };
    for fill in [Fill::Translucent, Fill::Glass] {
        for darker in [0.0, 0.5, 1.0] {
            let ground = over_the_desktop(darker);
            let picture = (0..4).map(|_| frame(&mut gpu, &ctx, of(fill, fill), &colour(ground.tint()), &page)).last().expect("frames");
            for rect in [CARD, CARD.translate(vec2(0.0, 250.0))] {
                let (c, beside) = (at(&picture, rect.center()), at(&picture, rect.right_center() + vec2(60.0, 0.0)));
                assert_eq!(c.a() < 255, darker < 1.0, "{fill:?}, {darker} darker: the desktop is seen, {c:?}");
                assert!(seen(c, 0).g() > seen(beside, 0).g() + 6, "{fill:?}, {darker} darker: a surface over a black desktop, {c:?} beside {beside:?}");
                let tokens = theme::tokens().over(Material::PANEL.ground());
                for (word, desktop) in [tokens.fg, tokens.fg_2, tokens.fg_3, tokens.accent].into_iter().flat_map(|w| [(w, 255), (w, 0), (w, 128)]) {
                    let on = seen(c, desktop);
                    assert!(look::contrast(word, on) >= look::AA, "{fill:?}, {darker} darker: {word:?} on {on:?} ({c:?}) over {desktop}");
                }
            }
        }
    }
    crate::see_through::OF_A_TEST.set(None);
}

/// A window of glass over such a page is in the place of what it covers: nothing of the page is seen through it but blurred, and where the
/// page has nothing the desktop is seen in it, less than beside it. So is the page around it, blurred and darker.
#[test]
fn a_window_over_a_see_through_page_shows_nothing_of_it_sharp() {
    let ground = over_the_desktop(0.0);
    let Some((mut gpu, ctx)) = started() else { return };
    let window = Rect::from_min_size(pos2(200.0, 150.0), vec2(400.0, 300.0));
    let page = |lines: bool| move |p: &Painter| {
        if lines {
            for i in 0..75 {
                p.rect_filled(Rect::from_min_size(pos2(12.0 * i as f32, 0.0), vec2(6.0, SIZE.y)), 0.0, Color32::WHITE);
            }
        }
        let over = p.clone().with_layer_id(egui::LayerId::new(egui::Order::Foreground, Id::unique("test-window")));
        crate::glass::page(&over, Id::unique("test-page"), Rect::from_min_size(Pos2::ZERO, SIZE), theme::black(0.5), 1.0).window(&over, window, 18.0);
    };
    let mut drawn = |fill: Fill, lines: bool| (0..4).map(|_| frame(&mut gpu, &ctx, of(Fill::Plain, fill), &colour(ground.tint()), &page(lines))).last().expect("frames");
    for fill in [Fill::Translucent, Fill::Glass] {
        let bare = drawn(fill, false);
        let (inside, beside) = (at(&bare, window.center()), at(&bare, pos2(60.0, 300.0)));
        assert!(inside.a() < 250, "{fill:?}: the desktop is seen in it, {inside:?}");
        assert!(inside.a() > (ground.opacity * 255.0) as u8 && beside.a() < 255, "{fill:?}: {inside:?} beside {beside:?}");
        let tokens = theme::tokens().over(Material::PANEL.ground());
        for (word, desktop) in [tokens.fg, tokens.fg_2, tokens.fg_3].into_iter().flat_map(|w| [(w, 255), (w, 0)]) {
            assert!(look::contrast(word, seen(inside, desktop)) >= look::AA, "{fill:?}: {word:?} on {inside:?} over {desktop}");
        }
        let lines = drawn(fill, true);
        for desktop in [0, 255] {
            let row: Vec<u8> = (0..96).map(|x| seen(at(&lines, window.center() + vec2(x as f32 - 48.0, 0.0)), desktop).g()).collect();
            let (least, most) = (row.iter().min().unwrap_or(&0), row.iter().max().unwrap_or(&0));
            assert!(most - least <= 4, "{fill:?}: lines of the page are seen in the window over {desktop}: {row:?}");
        }
    }
    crate::see_through::OF_A_TEST.set(None);
}

/// A menu over the page is of what elements are: opaque where they are plain, and of what lies under it (blurred, dark enough for words
/// in their usual colours) where they let it through.
#[test]
fn a_menu_is_of_what_elements_are_made_of() {
    let Some((mut gpu, ctx)) = started() else { return };
    let menu = Rect::from_min_size(pos2(300.0, 200.0), vec2(220.0, 240.0));
    let page = |p: &Painter| {
        stripes(p);
        let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("test-menu"));
        crate::front::layer(p.ctx(), layer, true);
        crate::widgets::panel(&p.clone().with_layer_id(layer), menu, 14.0);
    };
    for fill in [Fill::Plain, Fill::Translucent, Fill::Glass] {
        let picture = (0..4).map(|_| frame(&mut gpu, &ctx, of(fill, Fill::Plain), &|_| {}, &page)).last().expect("frames");
        let row: Vec<Color32> = (0..160).map(|x| at(&picture, menu.center() + vec2(x as f32 - 80.0, 0.0))).collect();
        let red = |f: fn(u8, u8) -> u8| row.iter().map(|c| c.r()).reduce(f).unwrap_or(0);
        assert!(red(u8::max) - red(u8::min) <= 6, "{fill:?}: the stripes are blurred: {row:?}");
        let (c, t) = (row[80], theme::tokens());
        assert_eq!(c.r() > c.b() + 1, fill != Fill::Plain, "{fill:?}: {c:?} has the colour of what is under it");
        for word in [t.fg, t.fg_2, t.fg_3] {
            assert!(look::contrast(word, c) >= look::AA, "{fill:?}: {word:?} on {c:?}");
        }
    }
}

/// The panel of glass is cut by its shader, a page's surface by its triangles: both along the same outline, for every corner.
#[test]
fn the_shader_and_the_triangles_cut_the_same_corners() {
    let area = Rect::from_min_size(Pos2::ZERO, SIZE);
    for corners in Corners::ALL {
        looks::with(Looks { corners, ..Looks::ORBITERS }, || {
            let rings = Rings::new(CARD, 24.0, corners, Size::Frame);
            let mut ring = Vec::new();
            for inset in [0.0, 6.0, 14.0] {
                rings.at(inset, &mut ring);
                for (p, way) in &ring {
                    let d = glass::distance_of(CARD, area, 24.0, *p);
                    // (A squircle's next ring is another squircle: a little off along the corner. A notch's inner corner is met square.)
                    let off = if corners == Corners::Rabbet { 0.42 } else { 0.2 };
                    assert!((d + inset).abs() < 0.2 + off * inset, "{corners:?}: {p:?} is {d} from the outline, not {inset}");
                    assert!((way.length() - 1.0).abs() < 1e-3);
                    if inset > 0.0 {
                        assert!(glass::distance_of(CARD, area, 24.0, *p + *way * 0.5) > d - 0.05, "{corners:?}: {way:?} is the way out at {p:?}");
                    }
                }
            }
        });
    }
}

/// The line over a picture is the whole outline's, cut where the picture ends: as if every triangle of it were cut.
#[test]
fn a_line_over_a_picture_is_cut_where_it_ends() {
    let area = |m: &Mesh| -> f32 {
        let at = |i: u32| m.vertices[i as usize].pos;
        m.indices.chunks_exact(3).map(|t| ((at(t[1]) - at(t[0])).rot90().dot(at(t[2]) - at(t[0]))).abs() * 0.5).sum()
    };
    for corners in Corners::ALL {
        let line = rim(&Rings::new(CARD, 18.0, corners, Size::Element), 0.6, 0.3, 1.0, 1.0);
        for part in [CARD.expand(4.0), Rect::from_min_max(CARD.min, pos2(CARD.right(), CARD.top() + 90.0)), CARD.shrink(30.0), Rect::from_min_max(pos2(CARD.left() + 5.0, 0.0), pos2(CARD.left() + 7.0, 900.0))] {
            let all = paint::clip_mesh_to_convex(&line, &[part.left_top(), part.right_top(), part.right_bottom(), part.left_bottom()]);
            let cut = within(line.clone(), part);
            assert!(cut.is_valid() && (area(&cut) - area(&all)).abs() < 0.05, "{corners:?} {part:?}: {} of {}", area(&cut), area(&all));
            assert!(cut.indices.iter().all(|i| part.expand(0.01).contains(cut.vertices[*i as usize].pos)));
        }
    }
}

/// A grey mark on the bare page is a surface like a white one; on a card that is a drawing of its own, marks stay what they are.
#[test]
fn a_grey_mark_is_a_surface_and_one_on_a_drawn_card_stays() {
    let page = |p: &Painter| {
        p.rect_filled(Rect::from_min_size(pos2(600.0, 20.0), vec2(120.0, 28.0)), theme::radius(14.0), theme::alpha(Color32::from_rgb(0xb1, 0xb1, 0xb8), 0.14));
        p.add(Shape::mesh(paint::convex_mesh(&looks::outline(CARD, [18.0; 4], Corners::Rounded), |at| theme::mix(theme::ink_800(), theme::ink_950(), (at.y - CARD.top()) / CARD.height()), 0.5)));
        p.rect_filled(Rect::from_min_size(CARD.min + vec2(12.0, 12.0), vec2(50.0, 24.0)), theme::radius(12.0), theme::black(0.55));
        p.rect_filled(Rect::from_min_size(CARD.min + vec2(80.0, 12.0), vec2(50.0, 24.0)), theme::radius(12.0), theme::white(0.1));
    };
    let (usual, plain) = (drawn(of(Fill::Transparent, Fill::Glass), &page), drawn(of(Fill::Plain, Fill::Glass), &page));
    let changed: Vec<usize> = (0..usual.len()).filter(|i| usual[*i] != plain[*i]).collect();
    assert_eq!((usual.len(), changed), (plain.len(), vec![0]));
}
