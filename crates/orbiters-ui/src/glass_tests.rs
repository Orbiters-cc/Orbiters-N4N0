use super::*;
use crate::offscreen::Offscreen;
use egui::epaint::ColorImage;

const SIZE: egui::Vec2 = vec2(900.0, 640.0);
const ID: &str = "glass-test";

fn layer() -> LayerId {
    LayerId::new(egui::Order::Foreground, Id::unique("glass-test-layer"))
}

/// One frame of a page that `page` paints, with a panel over it when `open`; its picture.
fn frame(gpu: &mut Offscreen, ctx: &Context, size: egui::Vec2, open: Option<(Rect, f32)>, words: bool, page: &dyn Fn(&Painter)) -> ColorImage {
    surface::set_textures(ctx, gpu.textures());
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() };
    let ui = |ui: &mut egui::Ui| {
        page(ui.painter());
        if let Some((rect, t)) = open {
            crate::front::layer(ui.ctx(), layer(), true);
            let over = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).layer_id(layer()));
            let pane = panel(over.painter(), Id::unique(ID), ui.ctx().content_rect(), rect, 24.0, t);
            if words {
                pane.disc(over.painter(), rect.center(), 30.0);
            }
        }
    };
    gpu.frame(ctx, input, ui, true).expect("a frame").expect("its picture")
}

fn started() -> Option<(Offscreen, Context)> {
    let gpu = Offscreen::new().map_err(|e| eprintln!("no GPU: skipped ({e})")).ok()?;
    let ctx = Context::default();
    crate::install(&ctx);
    Some((gpu, ctx))
}

fn middle(size: egui::Vec2) -> Rect {
    Rect::from_center_size((size * 0.5).to_pos2(), size * 0.7)
}

#[test]
fn the_shader_is_valid() {
    let module = naga::front::wgsl::parse_str(&source()).expect("the glass's shader parses");
    let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty());
    validator.validate(&module).expect("the glass's shader is valid");
}

/// The flat inside is drawn without the lens: nothing of the edge may reach into it, in the corners either, at any size.
#[test]
fn nothing_of_the_edge_reaches_the_flat_inside() {
    let mut some = 0;
    for corners in Corners::ALL {
        crate::looks::with(crate::looks::Looks { corners, ..Default::default() }, || some += flat_insides(corners));
    }
    assert!(some > 500, "large panels have a flat inside: {some}");
    let small = Body::of(Rect::from_min_size(Pos2::ZERO, vec2(306.0, 54.0)), Rect::from_min_size(Pos2::ZERO, SIZE), 24.0, 1.0, &Material::PANEL);
    assert!(!inside(&small, &Material::PANEL).is_positive(), "a row has none");
}

fn flat_insides(corners: Corners) -> usize {
    let mut some = 0;
    for material in [Material::PANEL, Material::CLEAR, Material { depth: 60.0, ..Material::PANEL }] {
        for ppp in [1.0, 1.25, 1.5, 2.0, 3.0] {
            for (w, h) in [(306.0, 54.0), (120.0, 120.0), (300.0, 220.0), (640.0, 360.0), (1160.0, 840.0), (420.0, 1300.0)] {
                for radius in [0.0, 12.0, 24.0, 45.0] {
                    let area = Rect::from_min_size(Pos2::ZERO, vec2(2000.0, 2000.0));
                    let body = Body::of(Rect::from_min_size(pos2(33.3, 71.7), vec2(w, h)), area, radius, ppp, &material);
                    let r = inside(&body, &material);
                    if !r.is_positive() {
                        continue;
                    }
                    some += 1;
                    for p in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom(), r.center_top(), r.left_center()] {
                        let deep = -body.distance(p);
                        assert!(deep >= material.reach() * ppp, "{corners:?} {w}x{h} at {ppp}, radius {radius}: {deep} px at {p:?}");
                    }
                }
            }
        }
    }
    some
}

/// A page that stands still behind an open panel is neither drawn nor blurred again, and nothing asks for a frame; a page that
/// changes is; what was held goes when the panel closes, and an opening after a closing is glass again.
#[test]
fn a_still_page_is_not_drawn_again_and_a_closed_panel_holds_nothing() {
    let Some((mut gpu, ctx)) = started() else { return };
    let textures = gpu.textures().clone();
    let asked = Arc::new(AtomicUsize::new(0));
    let page = |colour: Color32| move |p: &Painter| {
        p.rect_filled(Rect::from_min_size(pos2(100.0, 100.0), vec2(500.0, 300.0)), 8.0, colour);
        p.text(pos2(120.0, 420.0), egui::Align2::LEFT_TOP, "words on the page", egui::FontId::proportional(18.0), Color32::WHITE);
    };
    let (red, blue) = (page(Color32::RED), page(Color32::BLUE));
    let open = Some((middle(SIZE), 1.0));
    frame(&mut gpu, &ctx, SIZE, None, true, &red);
    let first = frame(&mut gpu, &ctx, SIZE, open, true, &red);
    // (The atlas may take the page's words in a frame late.)
    let before = frame(&mut gpu, &ctx, SIZE, open, true, &red);
    let seen = |i: &ColorImage| i.pixels[450 + 200 * 900];
    assert!(seen(&first).r() > seen(&first).b() + 20, "glass in its first frame: {:?}", seen(&first));
    let made = made(&textures);
    let a = asked.clone();
    ctx.set_request_repaint_callback(move |_| {
        a.fetch_add(1, Ordering::Relaxed);
    });
    for _ in 0..5 {
        assert!(frame(&mut gpu, &ctx, SIZE, open, true, &red) == before);
    }
    assert_eq!(super::made(&textures), made, "a still page is drawn once");
    assert_eq!(asked.load(Ordering::Relaxed), 0, "and nothing asks for another frame");
    let after = frame(&mut gpu, &ctx, SIZE, open, true, &blue);
    assert_eq!(super::made(&textures), made + 1);
    assert!(seen(&after).b() > seen(&after).r() + 20, "the page's new colour is seen through it: {:?}", seen(&after));
    // Something in the page that changes in every frame is taken up in every other one, the last change too; a frame is asked for it.
    let made = super::made(&textures);
    asked.store(0, Ordering::Relaxed);
    for k in 0..10u8 {
        frame(&mut gpu, &ctx, SIZE, open, true, &page(Color32::from_rgb(k, 200, 0)));
    }
    let taken = super::made(&textures) - made;
    assert!((4..=5).contains(&taken), "{taken} of 10");
    assert!(asked.load(Ordering::Relaxed) > 0);
    let last = page(Color32::from_rgb(9, 200, 0));
    frame(&mut gpu, &ctx, SIZE, open, true, &last);
    let settled = super::made(&textures);
    assert!(settled - made > 4);
    frame(&mut gpu, &ctx, SIZE, open, true, &last);
    frame(&mut gpu, &ctx, SIZE, open, true, &last);
    assert_eq!(super::made(&textures), settled, "and then it is still again");
    // A resize while it is open: at once, one copy, of the new size.
    let small = vec2(700.0, 500.0);
    frame(&mut gpu, &ctx, small, Some((middle(small), 1.0)), true, &blue);
    assert_eq!((backdrop::count(&textures), super::made(&textures)), (1, settled + 1));
    frame(&mut gpu, &ctx, SIZE, None, true, &blue);
    assert_eq!(backdrop::count(&textures), 0, "closed: given back in the first frame without it");
    let again = frame(&mut gpu, &ctx, SIZE, open, true, &blue);
    assert!(seen(&again).b() > seen(&again).r() + 20);
}

/// Without a GPU, in Optimized, or where the last copies took too long: the plain panel, exactly, for as long as it is open.
#[test]
fn where_glass_cannot_be_the_panel_is_the_plain_one() {
    let Some((mut gpu, ctx)) = started() else { return };
    let textures = gpu.textures().clone();
    let rect = middle(SIZE);
    let page = |p: &Painter| {
        p.rect_filled(p.clip_rect(), 0.0, Color32::from_rgb(240, 200, 60));
    };
    let plain = theme::surface_strong();
    let at = |i: &ColorImage| i.pixels[450 + 320 * 900];
    let open = Some((rect, 1.0));
    textures.write().callback_resources.get_mut::<BackdropResources>().map(|r| (0..5).for_each(|_| r.meter.told(SLOW * 3.0, 450.0 * 320.0)));
    assert_eq!(at(&frame(&mut gpu, &ctx, SIZE, open, false, &page)), plain, "too slow");
    assert_eq!(backdrop::count(&textures), 0, "and nothing is held");
    textures.write().callback_resources.get_mut::<BackdropResources>().map(|r| (0..9).for_each(|_| r.meter.told(0.5, 450.0 * 320.0)));
    assert_eq!(at(&frame(&mut gpu, &ctx, SIZE, open, false, &page)), plain, "what it is does not change while it is open");
    frame(&mut gpu, &ctx, SIZE, None, false, &page);
    assert_ne!(at(&frame(&mut gpu, &ctx, SIZE, open, false, &page)), plain, "glass once it keeps up");
    frame(&mut gpu, &ctx, SIZE, None, false, &page);
    crate::with_optimized(true, || assert_eq!(at(&frame(&mut gpu, &ctx, SIZE, open, false, &page)), plain, "Optimized"));
    // No renderer at all.
    let ctx = Context::default();
    crate::install(&ctx);
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let pane = panel(ui.painter(), Id::unique(ID), ui.max_rect(), Rect::from_min_size(pos2(50.0, 50.0), vec2(300.0, 200.0)), 24.0, 1.0);
        assert!(!pane.is_glass() && pane.tokens() == theme::tokens());
        pane.disc(ui.painter(), pos2(100.0, 100.0), 10.0);
    });
    out.textures_delta.clear();
    assert!(!out.shapes.iter().any(|s| matches!(s.shape, Shape::Callback(_))));
}

/// Words are read on it over anything: over white, and over the brightest colours, no pixel of the body inside its rim passes
/// the grey its words' colours are chosen for, and those pass WCAG AA (4.5:1) on it. On every GPU the window can be on.
#[test]
fn words_are_readable_over_the_brightest_pages() {
    for material in [Material::PANEL, Material::CLEAR, Material::FROSTED] {
        let tokens = theme::tokens().over(material.ground());
        for c in [tokens.fg, tokens.fg_2, tokens.fg_3, tokens.accent] {
            assert!(look::contrast(c, material.ground()) >= look::AA, "{c:?} on {}", material.brightest);
        }
    }
    for adapter in Offscreen::every_window_gpu() {
        let name = adapter.get_info().name;
        let Ok(mut gpu) = Offscreen::on(adapter) else { continue };
        let ctx = Context::default();
        crate::install(&ctx);
        let rect = middle(SIZE);
        let mut worst = (0.0f32, Color32::BLACK, Color32::BLACK);
        for ground in [Color32::WHITE, Color32::YELLOW, Color32::from_rgb(0, 255, 255), Color32::GREEN, Color32::RED, Color32::from_rgb(255, 0, 255), Color32::from_rgb(255, 170, 60)] {
            let half = |p: &Painter| {
                p.rect_filled(p.clip_rect(), 0.0, Color32::WHITE);
                p.rect_filled(p.clip_rect().with_max_x(450.0), 0.0, ground);
            };
            let picture = frame(&mut gpu, &ctx, SIZE, Some((rect, 1.0)), false, &half);
            // (Its rim is a line of light: no word comes within 10 points of the outline, in the corners either.)
            let body = Body::of(rect, Rect::from_min_size(Pos2::ZERO, SIZE), 24.0, 1.0, &Material::PANEL);
            for y in rect.top() as usize..rect.bottom() as usize {
                for x in rect.left() as usize..rect.right() as usize {
                    if body.distance(pos2(x as f32 + 0.5, y as f32 + 0.5)) > -10.0 {
                        continue;
                    }
                    let c = picture.pixels[x + y * 900];
                    let l = look::luminance(c);
                    if l > worst.0 {
                        worst = (l, c, ground);
                    }
                }
            }
        }
        let contrast = |c| look::contrast(c, look::over(theme::white(CELL), worst.1));
        let t = theme::tokens().over(Material::PANEL.ground());
        eprintln!("{name}: brightest {:?} over {:?}: names {:.2}, text {:.2}, faint text {:.2}, in a cell", worst.1, worst.2, contrast(t.fg), contrast(t.fg_2), contrast(t.fg_3));
        assert!(worst.0 <= look::luminance(Material::PANEL.most()), "{name}: {worst:?}");
        assert!([t.fg, t.fg_2, t.fg_3].into_iter().all(|c| contrast(c) >= look::AA), "{name}");
    }
}

/// A background that moves by itself is seen through the glass: its new picture is taken up although the page's shapes are the
/// same, and only when it has one.
#[test]
fn a_moving_background_moves_behind_the_glass() {
    use crate::background::{self, Laid, Scene, Time};
    let Some((mut gpu, ctx)) = started() else { return };
    let textures = gpu.textures().clone();
    let mut at = |moved: f64| {
        let scene = background::Backdrop::of(Scene::GradientWaves);
        let page = move |p: &Painter| background::paint(p, Id::unique("glass-test-scene"), p.clip_rect(), &scene, Time::moved(moved), Laid { fade: 1.0, veil: 0.0, picture: false, size: None, radius: 0.0, fire: None });
        // (Taken up every other frame at most.)
        frame(&mut gpu, &ctx, SIZE, Some((middle(SIZE), 1.0)), false, &page);
        frame(&mut gpu, &ctx, SIZE, Some((middle(SIZE), 1.0)), false, &page);
        let picture = frame(&mut gpu, &ctx, SIZE, Some((middle(SIZE), 1.0)), false, &page);
        (made(&textures), picture.pixels[450 + 320 * 900])
    };
    let (one, seen) = at(5.0);
    assert_eq!(at(5.0).0, one, "the same moment");
    let (two, later) = at(12.0);
    assert_eq!(two, one + 1, "another");
    assert!(seen.r().max(seen.g()).max(seen.b()) > 30 && seen != later, "the background is in it: {seen:?}, {later:?}");
}

/// The first window after a start opens before the glass is made: it is the plain one until then, asks for a frame when the glass is
/// there, and comes to it without a jump; the next one is glass from its first frame, and so is the first where something of the page
/// had it made ahead.
#[test]
fn a_window_that_opens_before_the_glass_is_there_comes_to_it() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let Some((mut gpu, ctx)) = started() else { return };
    not_at_once(&mut gpu.textures().write().callback_resources);
    surface::set_textures(&ctx, gpu.textures());
    // Held back until the plain window was seen, whatever this computer keeps of shaders made before: whoever makes it waits here.
    let (held, holds) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    {
        let renderer = gpu.textures().read();
        let g = renderer.callback_resources.get::<GlassResources>().expect("the glass's room");
        let layout = renderer.callback_resources.get::<BackdropResources>().expect("the copies").composite_layout.clone();
        let (device, format, samples, made) = (g.device.clone(), g.format, g.samples, g.made.clone());
        std::thread::spawn(move || {
            made.get_or_init(|| {
                let _ = held.send(());
                let _ = released.recv();
                Pipelines::new(&device, format, samples, &layout)
            });
        });
    }
    holds.recv().expect("it is held");
    let asked = Arc::new(AtomicUsize::new(0));
    let a = asked.clone();
    ctx.set_request_repaint_callback(move |_| {
        a.fetch_add(1, Ordering::Relaxed);
    });
    let rect = middle(SIZE);
    let page = |p: &Painter| {
        p.rect_filled(p.clip_rect(), 0.0, Color32::from_rgb(230, 150, 60));
    };
    let mut time = 0.0;
    let mut shot = |open: bool| {
        time += 1.0 / 60.0;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(time), ..Default::default() };
        let ui = |ui: &mut egui::Ui| {
            page(ui.painter());
            if open {
                crate::front::layer(ui.ctx(), layer(), true);
                let over = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).layer_id(layer()));
                panel(over.painter(), Id::unique(ID), ui.ctx().content_rect(), rect, 24.0, 1.0);
            }
        };
        let looks = crate::looks::Looks { frames: Fill::Glass, ..crate::looks::Looks::ORBITERS };
        let picture = crate::looks::with(looks, || gpu.frame(&ctx, input, ui, true)).expect("a frame").expect("its picture");
        let at = |p: Pos2| picture.pixels[p.x as usize + p.y as usize * SIZE.x as usize];
        // (In it, and on the page around it.)
        [at(rect.center()), at(pos2(20.0, SIZE.y * 0.5))]
    };
    // (egui asks for a few frames of its own at first.)
    for _ in 0..3 {
        shot(true);
    }
    let plain = shot(true);
    let there = |ctx: &Context| surface::textures(ctx).is_some_and(|t| t.read().callback_resources.get::<GlassResources>().is_some_and(|g| g.made.get().is_some()));
    assert!(!there(&ctx), "it is held");
    let before = asked.load(Ordering::Relaxed);
    release.send(()).expect("it waits");
    for _ in 0..1200 {
        if there(&ctx) && asked.load(Ordering::Relaxed) > before {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(asked.load(Ordering::Relaxed) > before, "a frame is asked for when it is there");
    let mut last = plain;
    let apart = |a: Color32, b: Color32| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
    let mut seen = vec![plain];
    for _ in 0..24 {
        let now = shot(true);
        for (a, b) in now.into_iter().zip(last) {
            assert!(apart(a, b) <= 14, "a jump: {seen:?}, then {now:?}");
        }
        seen.push(now);
        last = now;
    }
    assert!(apart(last[0], plain[0]) > 8, "it is of what is behind it by now: {seen:?}");
    assert_eq!(shot(true), last, "and stays");
    shot(false);
    shot(false);
    let next = shot(true);
    assert!(next.into_iter().zip(last).all(|(a, b)| apart(a, b) <= 2), "the next one is glass at once: {next:?}, {last:?}");
}
