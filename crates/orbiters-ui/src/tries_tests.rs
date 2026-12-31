use super::*;
use crate::background::{self, Backdrop, Laid, Scene, Time};
use crate::offscreen::Offscreen;
use egui::epaint::ColorImage;
use egui::{Color32, Id, LayerId, Pos2, Rect, UiBuilder, pos2, vec2};

const SIZE: egui::Vec2 = vec2(800.0, 600.0);
const MARK: Color32 = Color32::from_rgb(0, 200, 90);
/// In the page, beside all that is drawn with a pipeline of its own.
const MARKED: Pos2 = pos2(60.0, 300.0);

/// The window's frame with all of it: the page's glow and a background, a scrolled page's blurred head, and a panel of glass over them.
struct Window {
    gpu: Offscreen,
    ctx: Context,
    time: f64,
}

impl Window {
    fn open() -> Option<Self> {
        let gpu = Offscreen::new().map_err(|e| eprintln!("no GPU: skipped ({e})")).ok()?;
        let ctx = Context::default();
        crate::install(&ctx);
        crate::surface::set_textures(&ctx, gpu.textures());
        Some(Self { gpu, ctx, time: 0.0 })
    }

    fn frame(&mut self, open: bool) -> ColorImage {
        self.time += 1.0;
        let textures = self.gpu.textures().clone();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(self.time), ..Default::default() };
        let page = |ui: &mut egui::Ui| {
            let half = vec2(SIZE.x / 2.0, SIZE.y / 2.0);
            crate::glow::paint(ui.painter(), Rect::from_min_size(Pos2::ZERO, half), crate::glow::Mood::Recording);
            background::paint_glow(ui.painter(), Rect::from_min_size(pos2(0.0, half.y), half), crate::glow::Mood::Recording);
            let scene = Backdrop::of(Scene::ALL[1]);
            background::paint(ui.painter(), Id::unique("tries-scene"), Rect::from_min_size(pos2(half.x, 0.0), vec2(half.x, SIZE.y)), &scene, Time::STILL, Laid::PAGE);
            let from = crate::blur::next_shape(ui);
            ui.painter().rect_filled(Rect::from_min_size(pos2(100.0, 10.0), vec2(300.0, 120.0)), 0.0, Color32::WHITE);
            ui.painter().rect_filled(Rect::from_center_size(MARKED, vec2(40.0, 40.0)), 0.0, MARK);
            crate::blur::under(ui, Id::unique("tries-head"), &textures, from, Rect::from_min_size(Pos2::ZERO, vec2(half.x, 60.0)));
            if !open {
                return;
            }
            let layer = LayerId::new(egui::Order::Foreground, Id::unique("tries-layer"));
            crate::front::layer(ui.ctx(), layer, true);
            let over = ui.new_child(UiBuilder::new().max_rect(ui.max_rect()).layer_id(layer));
            let rect = Rect::from_min_size(pos2(300.0, 200.0), vec2(400.0, 300.0));
            let _ = crate::glass::panel(over.painter(), Id::unique("tries-glass"), ui.ctx().content_rect(), rect, 24.0, 1.0);
        };
        self.gpu.frame(&self.ctx, input, page, true).expect("a frame").expect("its picture")
    }

    /// The page alone, and under the open panel.
    fn settled(&mut self) -> [ColorImage; 2] {
        [false, true].map(|open| (0..5).map(|_| self.frame(open)).last().expect("a frame"))
    }
}

/// How many pixels of `area` differ to the eye.
fn differ([a, b]: [&ColorImage; 2], area: Rect) -> usize {
    let w = SIZE.x as usize;
    let far = |p: Color32, q: Color32| (0..3).any(|k| p[k].abs_diff(q[k]) > 3);
    let cells = (area.top() as usize..area.bottom() as usize).flat_map(|y| (area.left() as usize..area.right() as usize).map(move |x| y * w + x));
    cells.filter(|&i| far(a.pixels[i], b.pixels[i])).count()
}

fn shown<'a>(what: &str, a: &'a [ColorImage; 2], b: &'a [ColorImage; 2]) -> [&'a ColorImage; 2] {
    let open = usize::from(what == "glass");
    [&a[open], &b[open]]
}

/// The compiler has no memory for any of the window's pipelines: the page is there all the same (a refused one in the frame
/// would be an error here, and an empty picture), they are asked for again after pauses that grow and in no frame between, and
/// once there is memory the window looks as one that never missed any.
#[test]
fn a_window_refused_its_pipelines_shows_its_page_and_gets_them_later() {
    let Some(mut whole) = Window::open() else { return };
    let wanted = whole.settled();
    seam::short(true);
    seam::count();
    let mut window = Window::open().expect("a GPU, as before");
    let plain = window.settled();
    let marked = |i: &[ColorImage; 2]| i[0].pixels[MARKED.x as usize + MARKED.y as usize * SIZE.x as usize];
    assert_eq!((marked(&wanted), marked(&plain)), (MARK, MARK), "the page");
    // The glows, the scene, the blurred head, and what glass is seen through.
    let parts = [
        ("glow", Rect::from_min_max(pos2(0.0, 140.0), pos2(400.0, 280.0))),
        ("glow behind the page", Rect::from_min_max(pos2(0.0, 330.0), pos2(400.0, 600.0))),
        ("background", Rect::from_min_max(pos2(420.0, 0.0), pos2(800.0, 180.0))),
        ("blur", Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 60.0))),
        ("glass", Rect::from_min_max(pos2(310.0, 210.0), pos2(690.0, 490.0))),
    ];
    for (what, area) in parts {
        assert!(differ(shown(what, &wanted, &plain), area) > 100, "{what} is plain while it is refused");
    }
    let refused = seam::count();
    assert!((5..12).contains(&refused), "each was asked for once: {refused}");

    let asked = |window: &mut Window, seconds: u64| {
        seam::pass(Duration::from_secs(seconds));
        window.settled();
        seam::count()
    };
    assert_eq!(asked(&mut window, 3), 0, "not within the pause");
    let again = asked(&mut window, 3);
    assert!((4..=refused).contains(&again), "once each after it, not in each frame: {again}");
    assert_eq!(asked(&mut window, 6), 0, "the next pause is longer");
    assert_eq!(asked(&mut window, 5), again);

    seam::short(false);
    assert_eq!(asked(&mut window, 15), 0);
    assert!(asked(&mut window, 6) >= again);
    // (The glow drifts: both at the same time.)
    whole.time = window.time;
    let (wanted, back) = (whole.settled(), window.settled());
    for (what, area) in parts {
        assert_eq!(differ(shown(what, &wanted, &back), area), 0, "{what} is back");
    }
    assert_eq!(asked(&mut window, 400), 0, "and nothing is asked for any more");
}

/// Only the glass has no memory: what is behind it is copied and there, and the panel is the plain one until the glass is made.
#[test]
fn a_panel_refused_its_glass_alone_is_plain_and_gets_it_later() {
    let Some(mut whole) = Window::open() else { return };
    let wanted = whole.settled();
    let glass = Rect::from_min_max(pos2(310.0, 210.0), pos2(690.0, 490.0));
    // (What it is seen through is made when the window opens, the glass with the first panel.)
    let mut window = Window::open().expect("a GPU, as before");
    seam::short_for("fn fs_inside_away(");
    let plain = window.settled();
    assert!(crate::backdrop::there(window.gpu.textures()), "what is behind it can be copied");
    assert!(differ([&wanted[1], &plain[1]], glass) > 100, "no glass");
    let marked = plain[1].pixels[MARKED.x as usize + MARKED.y as usize * SIZE.x as usize];
    assert!(marked.g() > 60 && marked.r() < 20, "the page, darkened: {marked:?}");
    seam::short(false);
    seam::pass(Duration::from_secs(6));
    window.settled();
    whole.time = window.time;
    assert_eq!(differ([&whole.settled()[1], &window.settled()[1]], glass), 0, "it is glass");
}

/// What production said, in the words of an English and a French Windows, is short memory; what is wrong in a shader is not.
#[test]
fn short_memory_is_told_from_a_mistake_in_any_language() {
    let of = |said: &str| Refusal::from_words(said.into());
    for said in [
        "Internal error in ID3D12Device::CreateGraphicsPipelineState: Not enough memory resources are available to complete this operation. (0x8007000E)",
        "Les ressources mémoire disponibles sont insuffisantes pour exécuter cette opération. (0x8007000E)",
    ] {
        assert_eq!((of(said).short, of(said).code), (true, Some(0x8007_000E)), "{said}");
    }
    let mistake = of("Validation Error\n\nCaused by:\n  In Device::create_render_pipeline, label = 'orbiters glass'\n    ShaderModule with 'orbiters glass' label is invalid");
    assert_eq!((mistake.short, mistake.code), (false, None));
}

/// On their threads, as in the window: one is made at a time, the next when it is done, and each is put where it belongs.
#[test]
fn retries_take_turns_on_their_thread() {
    struct Put(u32);
    let Some(gpu) = Offscreen::new().ok() else { return };
    let (ctx, textures) = (Context::default(), gpu.textures().clone());
    let tries = Tries::of(&mut textures.write().callback_resources);
    tries.all().at_once = false;
    let (began, begins) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    // (Neither answers before it is let: what one look finds is certain.)
    let wait = Arc::new(Mutex::new(wait));
    let waits = wait.clone();
    let short = || Refusal { short: true, code: None, said: String::new(), told: false };
    let b = began.clone();
    tries.put_off("first", short(), move || {
        b.send("first").unwrap();
        wait.lock().unwrap().recv().unwrap();
        Ok(Box::new(|r: &mut CallbackResources| drop(r.insert(Put(1)))))
    });
    tries.put_off("second", short(), move || {
        began.send("second").unwrap();
        waits.lock().unwrap().recv().unwrap();
        Err(short())
    });
    assert_eq!(look(&ctx, &textures).len(), 2);
    seam::pass(Duration::from_secs(6));
    assert_eq!(look(&ctx, &textures), []);
    assert_eq!(begins.recv(), Ok("first"));
    assert_eq!(look(&ctx, &textures), []);
    assert!(begins.try_recv().is_err(), "the second waits its turn");
    go.send(()).unwrap();
    // (Until its thread has answered.)
    let next = || std::iter::repeat_with(|| look(&ctx, &textures)).inspect(|_| std::thread::yield_now()).find(|n| !n.is_empty()).unwrap();
    assert_eq!(next(), [News::Back { what: "first", times: 1 }]);
    assert_eq!(textures.read().callback_resources.get::<Put>().map(|p| p.0), Some(1));
    go.send(()).unwrap();
    assert_eq!(next(), [News::Still { what: "second", times: 1, next: Duration::from_secs(10) }]);
    assert_eq!(begins.recv(), Ok("second"));
}

/// One that panics on its thread is asked for again later, and the next has its turn.
#[test]
fn a_retry_that_panics_does_not_stop_the_next() {
    let Some(gpu) = Offscreen::new().ok() else { return };
    let (ctx, textures) = (Context::default(), gpu.textures().clone());
    let tries = Tries::of(&mut textures.write().callback_resources);
    tries.all().at_once = false;
    let short = || Refusal { short: true, code: None, said: String::new(), told: false };
    tries.put_off("first", short(), || panic!("on purpose, for the test"));
    tries.put_off("second", short(), || Ok(done()));
    assert_eq!(look(&ctx, &textures).len(), 2);
    seam::pass(Duration::from_secs(6));
    let began = Instant::now();
    let mut news = Vec::new();
    while news.len() < 2 {
        assert!(began.elapsed() < Duration::from_secs(20), "it waits for good: {news:?}");
        news.extend(look(&ctx, &textures));
        std::thread::yield_now();
    }
    assert_eq!(news, [News::Still { what: "first", times: 1, next: Duration::from_secs(10) }, News::Back { what: "second", times: 1 }]);
}
