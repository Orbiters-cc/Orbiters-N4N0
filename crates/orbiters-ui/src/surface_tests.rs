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

/// The controls on a page's fixed head stay as they are while cards and pictures scroll under it; one that lies on a card
/// below the head, and one on a card opened over it, are drawn as on any card.
#[test]
fn what_scrolls_under_a_head_changes_nothing_on_it() {
    let Some((mut gpu, ctx)) = started() else { return };
    let textures = gpu.textures().clone();
    let picture = ctx.load_texture("test-picture", ColorImage::filled([4, 4], Color32::from_rgb(30, 90, 60)), egui::TextureOptions::LINEAR);
    let band = Rect::from_min_max(Pos2::ZERO, pos2(SIZE.x, 180.0));
    // A search field, a slider's ground, a switch of two (one of our own drawing, two of egui's).
    let field = Rect::from_min_size(pos2(120.0, 60.0), vec2(220.0, 40.0));
    let slider = Rect::from_min_size(pos2(400.0, 60.0), vec2(120.0, 40.0));
    let switch = Rect::from_min_size(pos2(560.0, 60.0), vec2(90.0, 40.0));
    let opened = Rect::from_min_size(pos2(680.0, 40.0), vec2(200.0, 80.0));
    let on_opened = Rect::from_min_size(pos2(700.0, 60.0), vec2(160.0, 40.0));
    let controls = |p: &Painter| {
        crate::widgets::frame(p, field, 12.0, theme::surface());
        p.rect_filled(slider, theme::radius(12.0), theme::white(0.05));
        p.rect_filled(switch, theme::radius(12.0), theme::ink_800());
        crate::widgets::frame(p, opened, 18.0, theme::surface());
        crate::widgets::frame(p, on_opened, 12.0, theme::surface());
    };
    // The page's cards: two that hold every control in turn, a picture between them; each card with a button on it.
    let button = |card: Rect| Rect::from_min_size(card.min + vec2(20.0, 200.0), vec2(160.0, 40.0));
    let cards = |scrolled: f32| [200.0, 760.0].map(|y| Rect::from_min_size(pos2(60.0, y - scrolled), vec2(830.0, 260.0)));
    let mut shot = |elements: Fill, scrolled: f32, head: bool| {
        let mut ui = |ui: &mut egui::Ui| {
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
                controls(ui.painter());
            }
        };
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), ..Default::default() };
        looks::with(of(elements, Fill::Glass), || {
            gpu.frame(&ctx, input(), &mut ui, false).expect("a frame");
            gpu.frame(&ctx, input(), &mut ui, true).expect("a frame").expect("its picture")
        })
    };
    let apart = |a: Color32, b: Color32| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
    for elements in [Fill::Plain, Fill::Translucent, Fill::Glass] {
        let rest = shot(elements, 0.0, true);
        // A card under the controls, the picture, the second card, half a card (its lower edge at y 80).
        for scrolled in [160.0, 200.0, 440.0, 720.0, 380.0] {
            let now = shot(elements, scrolled, true);
            for (name, control) in [("field", field), ("slider", slider), ("switch", switch), ("on a card over the head", on_opened)] {
                // (Its middle, and its outline's upper and lower edge.)
                for y in [control.top() + 1.0, control.center().y, control.bottom() - 2.0] {
                    let p = pos2(control.center().x, y);
                    let off = apart(at(&now, p), at(&rest, p));
                    assert!(off <= 2, "{elements:?}, {scrolled} down: the {name} at {p:?} is {:?}, at rest {:?}", at(&now, p), at(&rest, p));
                }
            }
            // What lies on the page's cards, below the head, is as it is without one.
            let bare = shot(elements, scrolled, false);
            for button in cards(scrolled).map(button).into_iter().filter(|b| b.top() > band.bottom() && b.bottom() < SIZE.y) {
                assert_eq!(at(&now, button.center()), at(&bare, button.center()), "{elements:?}, {scrolled} down: on a card at {button:?}");
            }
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
