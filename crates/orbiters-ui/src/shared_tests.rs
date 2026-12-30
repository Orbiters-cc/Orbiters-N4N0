//! The ends are what they join: a row and a window that share a picture and a name, driven frame by frame.
use super::*;
use crate::theme::Txt;
use egui::epaint::ClippedShape;

const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1280.0, 800.0) };
const TARGET: Rect = Rect { min: pos2(60.0, 60.0), max: pos2(1220.0, 740.0) };

fn row() -> Rect {
    Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0))
}

/// A page with one row and, once `window` says so, the window out of it.
struct Page {
    ctx: Context,
    now: f64,
    step: f64,
    row: Option<Rect>,
    key: &'static str,
    serial: u32,
    /// Open, closing, not there.
    open: Option<bool>,
    offline: bool,
}

/// Where the parts were drawn in a frame, as many times as they were.
#[derive(Debug, Default)]
struct Seen {
    t: f32,
    closed: bool,
    rect: Option<Rect>,
    faces: Vec<(Pos2, f32)>,
    names: Vec<(Rect, Color32)>,
    /// What only the window has, where and how large.
    own: Option<Rect>,
    grounds: usize,
    lines: usize,
}

const FACE: Color32 = Color32::from_rgb(200, 30, 60);
const GROUND: Color32 = Color32::from_rgb(20, 22, 24);

impl Page {
    fn new() -> Self {
        let ctx = Context::default();
        crate::fonts::install(&ctx);
        let mut page = Self { ctx, now: 0.0, step: 1.0 / 60.0, row: Some(row()), key: "one", serial: 1, open: None, offline: false };
        page.frame();
        page
    }

    fn frame(&mut self) -> Seen {
        self.now += self.step;
        let mut seen = Seen::default();
        let input = egui::RawInput { screen_rect: Some(SCREEN), time: Some(self.now), ..Default::default() };
        let (rect, key, open, serial, offline) = (self.row, self.key, self.open, self.serial, self.offline);
        let mut out = self.ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            let p = ui.painter().clone();
            if let Some(r) = rect {
                let mut taking = source(&p, Id::unique(key), Some(Id::unique("nova")), r);
                taking.ground(&p, Ground { rect: r, radius: 14.0, fill: GROUND, round: true }, |p| {
                    p.rect_filled(r, 14.0, GROUND);
                });
                let face = Rect::from_center_size(pos2(r.left() + 26.0, r.center().y), Vec2::splat(40.0));
                taking.part("picture", &p, |p| {
                    p.circle_filled(face.center(), 20.0, FACE);
                    face
                });
                let ink = if offline { Color32::from_gray(90) } else { Color32::from_gray(200) };
                taking.text("name", &p, pos2(r.left() + 58.0, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new("Nova", 13.5).color(ink), 200.0);
                widgets::text(&p, pos2(r.left() + 58.0, r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new("in a world", 12.0));
                taking.done(&p);
            }
            let Some(open) = open else { return };
            let f = window(&ctx, Id::unique(("test-window", serial)), row(), Some(Id::unique("nova")), TARGET, 24.0, open);
            let layer = LayerId::new(egui::Order::Foreground, Id::unique("test-layer"));
            let over = crate::front::painter(&ctx, layer);
            let page = glass::page(&over, Id::unique("test-glass"), SCREEN, theme::black(0.5 * f.dim), f.dim);
            f.paint(&over, page, theme::surface_strong(), None);
            let mut q = over.with_clip_rect(f.rect);
            q.multiply_opacity(f.content);
            let at = TARGET.translate(f.shift);
            f.flight().begin(&ctx, layer);
            let face = Rect::from_min_size(at.min + vec2(24.0, 200.0), Vec2::splat(80.0));
            f.flight().part("picture", &q, |p| {
                p.circle_filled(face.center(), 40.0, FACE);
                face
            });
            f.flight().text("name", &q, at.min + vec2(24.0, 310.0), Align2::LEFT_CENTER, &Txt::new("Nova", 20.0).color(Color32::from_gray(240)), 250.0);
            widgets::text(&q, at.min + vec2(24.0, 500.0), Align2::LEFT_CENTER, &Txt::new("their bio", 14.0));
            Flight::end(&ctx, layer);
            f.finish(&over);
            (seen.t, seen.closed, seen.rect) = (f.t, f.closed, Some(f.rect));
        });
        out.textures_delta.clear();
        for ClippedShape { shape, transform_after_tessellation: by, .. } in &out.shapes {
            match shape {
                Shape::Circle(c) if c.fill == FACE => seen.faces.push((c.center, c.radius)),
                Shape::Text(t) if t.galley.job.text == "Nova" => {
                    if t.opacity_factor > 0.0 {
                        seen.names.push((*by * t.galley.rect.translate(t.pos.to_vec2()), t.override_text_color.unwrap_or(t.fallback_color)));
                    }
                }
                Shape::Text(t) if t.galley.job.text == "their bio" && t.opacity_factor > 0.0 => seen.own = Some(*by * t.galley.rect.translate(t.pos.to_vec2())),
                Shape::Text(t) if t.galley.job.text == "in a world" => seen.lines += usize::from(t.opacity_factor > 0.0),
                Shape::Rect(r) if r.fill.to_opaque() == GROUND => seen.grounds += 1,
                _ => {}
            }
        }
        if seen.closed {
            self.open = None;
        }
        seen
    }

    /// Frames until the window is at rest or gone.
    fn run(&mut self) -> Vec<Seen> {
        let mut all = Vec::new();
        for _ in 0..400 {
            let s = self.frame();
            let end = s.closed || (self.open == Some(true) && s.t == 1.0);
            all.push(s);
            if end {
                return all;
            }
        }
        panic!("never at rest: {:?}", all.last());
    }
}

fn near(a: Rect, b: Rect, by: f32) -> bool {
    (a.min - b.min).length() < by && (a.max - b.max).length() < by
}

fn one(s: &Seen) -> ((Pos2, f32), (Rect, Color32)) {
    assert_eq!((s.faces.len(), s.names.len()), (1, 1), "each part once: {s:?}");
    (s.faces[0], s.names[0])
}

#[test]
fn every_part_is_drawn_once_from_the_frame_before_to_the_frame_after() {
    let mut page = Page::new();
    let still = page.frame();
    let (face, name) = one(&still);
    page.open = Some(true);
    let opening = page.run();
    // The pass of the press is the page at rest.
    assert_eq!(one(&opening[0]), (face, name));
    assert_eq!((opening[0].t, opening[0].grounds, opening[0].lines), (0.0, 1, 1));
    let mut last = face.0;
    let most = opening.windows(2).map(|w| (one(&w[0]).0 .0 - one(&w[1]).0 .0).length()).fold(0.0f32, f32::max);
    for s in &opening {
        let (f, n) = one(s);
        assert!((f.0 - last).length() <= most + 0.01);
        assert!(n.0.height() > 0.0);
        last = f.0;
    }
    // The last moving frame and the one at rest after it.
    let end = opening.last().unwrap();
    let after = page.frame();
    let ((ea, na), (eb, nb)) = (one(end), one(&after));
    assert_eq!((ea, na.1), (eb, nb.1));
    assert!(near(na.0, nb.0, 0.01), "{na:?} {nb:?}");
    assert_eq!((eb.0, eb.1), (TARGET.min + vec2(64.0, 240.0), 40.0));
    let before = &opening[opening.len() - 2];
    assert!((one(before).0 .0 - eb.0).length() < 0.25, "the last step is not one: {before:?}");
    // The row's place is empty, its line and ground with it.
    assert_eq!((after.grounds, after.lines), (0, 0));

    page.open = Some(false);
    let closing = page.run();
    assert!((one(&closing[0]).0 .0 - eb.0).length() < most * 0.5, "leaves from where it is");
    let end = closing.last().unwrap();
    let after = page.frame();
    assert!(end.closed && after.rect.is_none());
    for s in [end, &after] {
        let (f, n) = one(s);
        assert!((f.0 - face.0).length() < 0.01 && (f.1 - face.1).abs() < 0.01, "{f:?} {face:?}");
        assert!(near(n.0, name.0, 0.01) && n.1 == name.1, "{n:?} {name:?}");
        assert_eq!((s.grounds, s.lines), (1, 1), "its own again");
    }
    assert!((one(&closing[closing.len() - 2]).0 .0 - face.0).length() < 0.25);
}

/// The window draws its parts where it is at the moment; they are seen where the way has brought them, on one line from the row to their place.
#[test]
fn every_part_is_where_the_way_has_brought_it() {
    let mut page = Page::new();
    let (face, name) = one(&page.frame());
    page.open = Some(true);
    let opening = page.run();
    let (rest, words) = one(&page.frame());
    page.open = Some(false);
    let closing = page.run();
    for s in opening.iter().chain(&closing) {
        let (f, n) = one(s);
        let at = face.0.lerp(rest.0, s.t);
        assert!((f.0 - at).length() < 0.5 && (f.1 - lerp(face.1, rest.1, s.t)).abs() < 0.5, "{}: {f:?}, not {at:?}", s.t);
        // (Words by their left end; what they are high is their letters'.)
        let (left, line) = (lerp(name.0.left(), words.0.left(), s.t), lerp(name.0.center().y, words.0.center().y, s.t));
        assert!((n.0.left() - left).abs() < 3.0 && (n.0.center().y - line).abs() < 3.0, "{}: {:?}, not {left} {line}", s.t, n.0);
    }
}

#[test]
fn it_goes_past_its_place_once_by_a_few_points_both_ways() {
    for step in [1.0 / 30.0, 1.0 / 60.0, 1.0 / 144.0] {
        let mut page = Page::new();
        page.step = step;
        page.open = Some(true);
        let opening = page.run();
        let left = |s: &Seen| s.rect.unwrap().left();
        let past = opening.iter().map(|s| TARGET.left() - left(s)).fold(f32::MIN, f32::max);
        assert!((7.0..=OPEN_BOUNCE + 2.0).contains(&past), "{step}: {past}");
        // Once: after its peak it does not visibly go to the other side.
        let peak = opening.iter().position(|s| TARGET.left() - left(s) == past).unwrap();
        assert!(opening[peak..].iter().all(|s| left(s) - TARGET.left() < 1.0));
        assert!(opening.len() as f64 * step < 0.95, "{}", opening.len() as f64 * step);
        // The picture goes past with it, on the same frames.
        let face = one(&page.frame()).0 .0;
        assert!((one(&opening[peak]).0 .0 - face).length() > 3.0);
        // And the words, on the same frame: larger about the middle, none of them left behind or laid out anew.
        let (then, rest) = (opening[peak].own.unwrap(), page.frame().own.unwrap());
        let larger = then.width() / rest.width();
        assert!((1.005..1.05).contains(&larger), "{larger}");
        assert!(then.left() < rest.left() - 2.0 && then.left() > TARGET.left() - past, "{then:?} {rest:?}");
        page.open = Some(false);
        let closing = page.run();
        let low = closing.iter().map(|s| s.t).fold(f32::MAX, f32::min);
        assert!(low < 0.0, "{low}");
        let small = closing.iter().filter_map(|s| s.rect).map(|r| r.height()).fold(f32::MAX, f32::min);
        assert!((row().height() * 0.7..row().height() - 2.0).contains(&small), "{step}: {small}");
        closing.iter().for_each(|s| {
            one(s);
        });
    }
}

#[test]
fn turned_back_half_way_it_goes_on_from_where_it_is() {
    let mut page = Page::new();
    page.open = Some(true);
    let mut last = page.frame();
    while last.t < 0.55 {
        last = page.frame();
    }
    let before = one(&last).0 .0;
    page.open = Some(false);
    let next = page.frame();
    assert!((next.t - last.t).abs() < 0.2);
    assert!((one(&next).0 .0 - before).length() < 180.0, "carried on, no jump to an end");
    let mut last = next;
    while last.t > 0.3 {
        last = page.frame();
    }
    page.open = Some(true);
    let next = page.frame();
    assert!((next.t - last.t).abs() < 0.2, "{} {}", last.t, next.t);
    assert_eq!(page.run().last().unwrap().t, 1.0);
}

#[test]
fn it_closes_to_where_the_source_is_now() {
    let mut page = Page::new();
    page.open = Some(true);
    page.run();
    let moved = row().translate(vec2(0.0, -180.0));
    page.row = Some(moved);
    page.frame();
    page.open = Some(false);
    let end = page.run().pop().unwrap();
    assert!(near(end.rect.unwrap(), moved, 0.1), "{end:?}");
    // The same person in another group of the list, their first row gone.
    let mut page = Page::new();
    page.open = Some(true);
    page.run();
    (page.row, page.key) = (Some(moved), "another");
    page.frame();
    page.frame();
    page.open = Some(false);
    assert!(near(page.run().pop().unwrap().rect.unwrap(), moved, 0.1));
    // Moved on the way: followed.
    let mut page = Page::new();
    page.open = Some(true);
    page.run();
    page.open = Some(false);
    let mut last = page.frame();
    while last.t > 0.2 {
        last = page.frame();
    }
    page.row = Some(row().translate(vec2(0.0, 60.0)));
    let next = page.frame();
    assert!((one(&next).0 .0.y - one(&last).0 .0.y).abs() < 45.0);
    assert!(near(page.run().pop().unwrap().rect.unwrap(), page.row.unwrap(), 0.1));
}

#[test]
fn with_its_source_gone_it_closes_where_it_is() {
    let mut page = Page::new();
    page.open = Some(true);
    page.run();
    page.row = None;
    page.frame();
    page.frame();
    page.open = Some(false);
    let closing = page.run();
    assert!(closing.iter().filter_map(|s| s.rect).all(|r| (r.center() - TARGET.center()).length() < 1.0 && r.width() > TARGET.width() * 0.9));
    let after = page.frame();
    assert_eq!((after.faces.len(), after.names.len()), (0, 0));
}

#[test]
fn colour_and_size_go_from_the_one_to_the_other() {
    let mut page = Page::new();
    page.offline = true;
    page.open = Some(true);
    let opening = page.run();
    let shades: Vec<u8> = opening.iter().map(|s| one(s).1 .1.r()).collect();
    assert_eq!((shades[0], *shades.last().unwrap()), (90, 240));
    assert!(shades.windows(2).all(|w| w[1] as i32 - w[0] as i32 >= -6 && (w[1] as i32 - w[0] as i32) < 80), "{shades:?}");
    let sizes: Vec<f32> = opening.iter().map(|s| one(s).1 .0.width()).collect();
    assert!(sizes.windows(2).all(|w| (w[1] - w[0]).abs() < 8.0), "{sizes:?}");
}

#[test]
fn without_motion_it_is_there_and_back_at_once() {
    let mut page = Page::new();
    anim::set_live(&page.ctx, false);
    page.open = Some(true);
    assert!(page.run().len() <= 2);
    page.open = Some(false);
    assert!(page.run().len() <= 2);
    one(&page.frame());
}

#[test]
fn nothing_is_kept_once_it_is_closed() {
    let mut page = Page::new();
    page.open = Some(true);
    page.run();
    assert!(is_out(&page.ctx, Id::unique("one")));
    page.open = Some(false);
    page.run();
    assert!(!is_out(&page.ctx, Id::unique("one")));
    // A window dropped without closing gives its source back.
    page.serial = 2;
    page.open = Some(true);
    page.run();
    page.open = None;
    page.frame();
    page.frame();
    page.frame();
    one(&page.frame());
}

#[test]
fn a_picture_fills_any_shape_unstretched() {
    let pic = Picture::new(TextureId::default(), vec2(1600.0, 900.0), Fit::Cover, [8.0; 4]);
    for size in [vec2(300.0, 54.0), vec2(300.0, 225.0), vec2(80.0, 200.0)] {
        let (at, uv) = pic.laid(Rect::from_min_size(pos2(10.0, 10.0), size));
        assert_eq!(at.size(), size);
        assert!((at.width() / (uv.width() * 1600.0) - at.height() / (uv.height() * 900.0)).abs() < 1e-3);
    }
    let end = Picture { fit: Fit::End, ..pic };
    let (at, uv) = end.laid(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 54.0)));
    assert_eq!((at.right(), at.width(), uv.width()), (300.0, 96.0, 1.0));
}

/// A window that has springs of its own ([`crate::viewer`]): its source gives at the speed it arrives with.
#[test]
fn a_way_of_ones_own_ends_in_the_same_bounce() {
    let page = Page::new();
    let (id, from) = (Id::unique("own-way"), row());
    let mut now = 1.0;
    let mut step = |open: bool| {
        now += 1.0 / 60.0;
        let mut way = None;
        let input = egui::RawInput { screen_rect: Some(SCREEN), time: Some(now), ..Default::default() };
        page.ctx.run_ui(input, |ui| way = Some(travel(ui.ctx(), id, open, from, TARGET))).textures_delta.clear();
        way.unwrap()
    };
    let out: Vec<_> = (0..90).map(|_| step(true)).collect();
    let most = out.iter().map(|w| w.t).fold(0.0, f32::max);
    assert!(most > 1.005 && out.last().unwrap().t == 1.0 && out.iter().all(|w| !w.done && w.landing == 1.0), "{most}");
    let mut back = vec![step(false)];
    while !back.last().unwrap().done {
        assert!(back.len() < 120);
        back.push(step(false));
    }
    let width = |w: &morph::Travel| if w.landed { from.width() * w.landing } else { from.width() + (TARGET.width() - from.width()) * w.t };
    let widths: Vec<f32> = back.iter().map(width).collect();
    let at = back.iter().position(|w| w.landed).expect("lands");
    let speed = |i: usize| widths[i - 1] - widths[i];
    assert!(speed(at) > 0.0 && speed(at) <= speed(at - 1) * 1.05, "no bump of its own: {widths:?}");
    assert!(back[at..].iter().any(|w| w.landing < 0.995) && back.last().unwrap().landing == 1.0);
}
