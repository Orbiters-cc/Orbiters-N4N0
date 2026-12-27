//! The band against the website's layers worked out one after the other on the CPU, on both of this computer's GPUs. With
//! `ORBITERS_BLUR_OUT=<folder>` the pictures are written there, sharp and under the band, to put beside a browser's.

use super::*;
use crate::offscreen::{save_png, Offscreen};
use egui::{vec2, Color32, ColorImage, RawInput};

const SIZE: egui::Vec2 = egui::Vec2::new(1000.0, 220.0);

/// Light and dark parts, thin lines, small squares: what shows a blur that is too strong, too weak or in the wrong place.
fn content(ui: &Ui, dy: f32) {
    let p = ui.painter();
    let fill = |x: f32, y: f32, w: f32, h: f32, c: Color32| {
        p.rect_filled(Rect::from_min_size(pos2(x, y + dy), vec2(w, h)), 0.0, c);
    };
    fill(20.0, -10.0, 200.0, 210.0, Color32::from_rgb(235, 240, 250));
    fill(240.0, 18.0, 200.0, 182.0, Color32::from_rgb(0, 224, 110));
    fill(460.0, 0.0, 180.0, 200.0, Color32::from_rgb(30, 30, 36));
    for i in 0..15 {
        fill(460.0 + 12.0 * i as f32, 0.0, 1.0, 200.0, Color32::WHITE);
        fill(30.0, 14.0 * i as f32 + 3.0, 80.0 + ((i * 37) % 100) as f32, 6.0, Color32::from_rgb(20, 20, 30));
    }
    for (row, col) in (0..10).flat_map(|r| (0..10).map(move |c| (r, c))).filter(|(r, c)| (r + c) % 2 == 1) {
        let of = |k: usize| ((row * 71 + col * 131 + k * 97) * 57 % 256) as u8;
        fill(660.0 + 20.0 * col as f32, 20.0 * row as f32, 20.0, 20.0, Color32::from_rgb(of(0), of(1), of(2)));
    }
    p.circle_filled(pos2(930.0, 60.0 + dy), 50.0, Color32::from_rgb(255, 80, 60));
}

fn frame(off: &mut Offscreen, ctx: &egui::Context, ppp: f32, band: Option<f32>, dy: f32) -> ColorImage {
    let textures = off.textures().clone();
    let input = || {
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        raw
    };
    let draw = |ui: &mut Ui| {
        ui.painter().rect_filled(ui.ctx().content_rect(), 0.0, Color32::from_rgb(12, 14, 18));
        let from = next_shape(ui);
        // The page itself passes under too, so that the band has no see-through part to compare.
        ui.painter().rect_filled(ui.ctx().content_rect(), 0.0, Color32::from_rgb(12, 14, 18));
        content(ui, dy);
        if let Some(h) = band {
            under(ui, Id::unique("blur-test"), &textures, from, Rect::from_min_size(egui::Pos2::ZERO, vec2(SIZE.x, h)));
            tint(ui, 0.0, &[0.0, SIZE.x].map(|x| Tinted { x, bottom: h, strength: 1.0 }));
        }
    };
    // (The first frame's band waits for the font atlas.)
    off.frame(ctx, input(), draw, false).expect("a frame");
    off.frame(ctx, input(), draw, true).expect("a frame").expect("its picture")
}

type Picture = Vec<[f32; 3]>;

/// A gaussian whose reads past the edges are mirrored, as `backdrop-filter`'s.
fn gaussian(src: &Picture, w: usize, h: usize, sigma: f32) -> Picture {
    let reach = (3.5 * sigma).ceil() as i64;
    let k: Vec<f32> = (-reach..=reach).map(|d| (-0.5 * (d as f32 / sigma).powi(2)).exp()).collect();
    let total: f32 = k.iter().sum();
    let mirror = |v: i64, n: usize| {
        let m = v.rem_euclid(2 * n as i64) as usize;
        if m < n { m } else { 2 * n - 1 - m }
    };
    let pass = |src: &Picture, across: bool| -> Picture {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let mut sum = [0.0; 3];
                for (j, weight) in k.iter().enumerate() {
                    let d = j as i64 - reach;
                    let at = if across { y * w + mirror(x as i64 + d, w) } else { mirror(y as i64 + d, h) * w + x };
                    for c in 0..3 {
                        sum[c] += src[at][c] * weight;
                    }
                }
                sum.map(|v| v / total)
            })
            .collect()
    };
    pass(&pass(src, true), false)
}

/// The website's layers over the top `band` points of `sharp`.
fn website(sharp: &ColorImage, ppp: f32, band: f32) -> Picture {
    let (w, h) = (sharp.width(), (band * ppp).round() as usize);
    let mut c: Picture = sharp.pixels[..w * h].iter().map(|p| [p.r(), p.g(), p.b()].map(f32::from)).collect();
    let y = |i: usize| ((i / w) as f32 + 0.5) / ppp;
    for l in &LAYERS {
        let b = gaussian(&c, w, h, l.sigma * ppp);
        for (i, (c, b)) in c.iter_mut().zip(&b).enumerate() {
            let m = mask(l, y(i) - (band - BAR));
            *c = std::array::from_fn(|k| c[k] * (1.0 - m) + b[k] * m);
        }
    }
    for (i, c) in c.iter_mut().enumerate() {
        let t = TINT.0 * ((band - y(i)) / (BAR - TINT.1)).clamp(0.0, 1.0);
        *c = c.map(|v| v * (1.0 - t));
    }
    c
}

#[test]
fn a_band_is_the_websites_navigation_bar() {
    let out = std::env::var("ORBITERS_BLUR_OUT").ok();
    let gpus = Offscreen::every_window_gpu();
    if gpus.is_empty() {
        eprintln!("no GPU here: nothing compared");
    }
    let mut worked_out: [Option<(ColorImage, Picture)>; 2] = [None, None];
    for adapter in gpus {
        let name = format!("{:?}", adapter.get_info().device_type);
        let mut off = Offscreen::on(adapter).expect("a device");
        for ((ppp, band), known) in [(1.0, 80.0), (2.0, 140.0)].into_iter().zip(&mut worked_out) {
            let ctx = egui::Context::default();
            let sharp = frame(&mut off, &ctx, ppp, None, 0.0);
            let shown = frame(&mut off, &ctx, ppp, Some(band), 0.0);
            if let Some(out) = &out {
                let to = |what: &str| std::path::Path::new(out).join(format!("{what}-{ppp}-{band}-{name}.png"));
                save_png(&to("sharp"), &sharp).unwrap();
                save_png(&to("n4n0"), &shown).unwrap();
            }
            // The slow part, done again only where this GPU draws the sharp picture otherwise than the last one.
            if known.as_ref().is_none_or(|(of, _)| of.pixels != sharp.pixels) {
                *known = Some((sharp.clone(), website(&sharp, ppp, band)));
            }
            let (_, want) = known.as_ref().expect("worked out above");
            let mut off_by: Vec<f32> = want.iter().zip(&shown.pixels).flat_map(|(a, b)| [b.r(), b.g(), b.b()].into_iter().zip(*a).map(|(b, a)| (f32::from(b) - a).abs())).collect();
            off_by.sort_by(f32::total_cmp);
            let mean = off_by.iter().sum::<f32>() / off_by.len() as f32;
            let (p99, most) = (off_by[off_by.len() * 99 / 100], off_by[off_by.len() - 1]);
            println!("{name} {ppp}x {band}: mean {mean:.2} p99 {p99:.1} most {most:.1} of 255");
            assert!(mean < 1.5 && p99 < 9.0 && most < 24.0, "{name} {ppp}x {band}: mean {mean:.2} p99 {p99:.1} most {most:.1}");
            let below = want.len();
            assert_eq!(sharp.pixels[below..], shown.pixels[below..], "nothing changes under the band");
        }
    }
}

#[test]
fn a_band_is_blurred_again_only_when_something_under_it_moved() {
    let Some(adapter) = Offscreen::every_window_gpu().into_iter().next() else { return };
    let mut off = Offscreen::on(adapter).expect("a device");
    let ctx = egui::Context::default();
    let blurs = |off: &Offscreen| {
        let r = off.textures().read();
        r.callback_resources.get::<BlurResources>().and_then(|b| b.bands.values().next()).map_or(0, |b| b.blurs)
    };
    frame(&mut off, &ctx, 1.0, Some(80.0), 0.0);
    let first = blurs(&off);
    assert!(first > 0, "blurred once");
    for _ in 0..5 {
        frame(&mut off, &ctx, 1.0, Some(80.0), 0.0);
    }
    assert_eq!(blurs(&off), first, "still content is blurred once");
    frame(&mut off, &ctx, 1.0, Some(80.0), -3.0);
    assert_eq!(blurs(&off), first + 1, "scrolled content is blurred again");
}

/// Batch 1233, row 8: two columns with a band each (the project cards, and the side panel's cards, whose band reaches further
/// down): one ends where the other starts, and neither takes anything from the other's.
#[test]
fn a_band_beside_another_leaves_it_whole() {
    let Some(adapter) = Offscreen::every_window_gpu().into_iter().next() else { return };
    let mut off = Offscreen::on(adapter).expect("a device");
    let textures = off.textures().clone();
    let ctx = egui::Context::default();
    let middle = SIZE.x / 2.0;
    let input = || RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut picture = |other: bool| {
        let mut draw = |ui: &mut Ui| {
            ui.painter().rect_filled(ui.ctx().content_rect(), 0.0, Color32::BLACK);
            let left = next_shape(ui);
            ui.painter().rect_filled(Rect::from_min_max(pos2(20.0, -10.0), pos2(middle - 20.0, 200.0)), 0.0, Color32::WHITE);
            let right = next_shape(ui);
            ui.painter().rect_filled(Rect::from_min_max(pos2(middle + 20.0, -10.0), pos2(SIZE.x - 20.0, 200.0)), 0.0, Color32::WHITE);
            under(ui, Id::unique("right"), &textures, right, Rect::from_min_max(pos2(middle, 0.0), pos2(SIZE.x, 140.0)));
            if other {
                under(ui, Id::unique("left"), &textures, left, Rect::from_min_max(egui::Pos2::ZERO, pos2(middle, 100.0)));
            }
        };
        off.frame(&ctx, input(), &mut draw, false).expect("a frame");
        off.frame(&ctx, input(), &mut draw, true).expect("a frame").expect("its picture")
    };
    let (alone, beside) = (picture(false), picture(true));
    let at = |c: &ColorImage, x: f32, y: usize| c.pixels[y * c.width() + x as usize].r();
    assert!(at(&alone, middle + 200.0, 50) > 200, "the right column shows under its band");
    for y in [10, 50, 90, 120, 160] {
        for x in [middle + 60.0, middle + 200.0] {
            assert_eq!(at(&beside, x, y), at(&alone, x, y), "at {x}, {y}");
        }
    }
    assert!(at(&beside, middle - 200.0, 50) > 200, "and so does the left one under its own");
}

/// Batch 1234, rows 1 and 4: a picture the app draws itself (a capture's live card, a project's 3D preview) goes on under the band
/// as it is above it, not the flat picture it lies on; drawn again in the same texture, the band follows.
#[test]
fn the_apps_own_pictures_are_under_the_band_too() {
    let Some(adapter) = Offscreen::every_window_gpu().into_iter().next() else { return };
    let mut off = Offscreen::on(adapter).expect("a device");
    let textures = off.textures().clone();
    let ctx = egui::Context::default();
    let size = wgpu::Extent3d { width: 16, height: 16, depth_or_array_layers: 1 };
    let own = off.device().create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let queue = off.queue().clone();
    let draw_own = |c: [u8; 4]| {
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(64), rows_per_image: None };
        queue.write_texture(own.as_image_copy(), &c.repeat(256), layout, size);
    };
    let id = textures.write().register_native_texture(off.device(), &own.create_view(&Default::default()), wgpu::FilterMode::Linear);
    let card = Rect::from_min_max(pos2(100.0, -60.0), pos2(900.0, 200.0));
    let mut picture = |off: &mut Offscreen| {
        let mut draw = |ui: &mut Ui| {
            ui.painter().rect_filled(ui.ctx().content_rect(), 0.0, Color32::BLACK);
            let from = next_shape(ui);
            ui.painter().rect_filled(card, 0.0, Color32::from_rgb(0, 0, 255));
            ui.painter().image(id, card, Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            under(ui, Id::unique("own"), &textures, from, Rect::from_min_size(egui::Pos2::ZERO, vec2(SIZE.x, 100.0)));
        };
        let input = || RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
        off.frame(&ctx, input(), &mut draw, false).expect("a frame");
        off.frame(&ctx, input(), &mut draw, true).expect("a frame").expect("its picture")
    };
    for want in [[255u8, 0, 0], [0, 255, 0]] {
        draw_own([want[0], want[1], want[2], 255]);
        let shown = picture(&mut off);
        for y in [30, 60, 90, 99, 100, 101, 150] {
            let got = shown.pixels[y * shown.width() + 500];
            for (g, w) in [got.r(), got.g(), got.b()].into_iter().zip(want) {
                assert!(g.abs_diff(w) < 4, "at {y}: {got:?}, not {want:?}");
            }
        }
    }
}

/// The darkening goes on left of the page it is drawn in, whose clip starts at its edge: cut there, it stood as a line beside the navigation.
#[test]
fn the_darkening_goes_on_beside_the_page() {
    let ctx = egui::Context::default();
    let page = Rect::from_min_max(pos2(200.0, 0.0), pos2(600.0, 400.0));
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), page.max)), ..Default::default() }, |ui| {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(page));
        ui.set_clip_rect(page);
        tint(&ui, 0.0, &[Tinted { x: 120.0, bottom: 150.0, strength: 0.0 }, Tinted { x: 600.0, bottom: 150.0, strength: 1.0 }]);
    });
    out.textures_delta.clear();
    let mesh = out.shapes.iter().find(|s| matches!(s.shape, egui::Shape::Mesh(_))).expect("the darkening");
    assert_eq!((mesh.clip_rect.left(), mesh.clip_rect.right()), (120.0, 600.0));
}

// TEMPORARY (batch 1237): what each stage of a first blur costs in this process.
/// Dispatched in one pass or drawn pass by pass (a GPU without compute), a band is the same picture.
#[test]
fn a_band_is_the_same_dispatched_or_drawn() {
    for adapter in Offscreen::every_window_gpu() {
        let name = adapter.get_info().name;
        for ppp in [1.0, 1.5, 2.0] {
            let one = |dispatched: bool| {
                let mut off = Offscreen::on(adapter.clone()).expect("a device");
                assert!(dispatches(&off.device().limits()), "{name}");
                off.blur_as(dispatched);
                let ctx = egui::Context::default();
                frame(&mut off, &ctx, ppp, Some(120.0), 0.0);
                // Moved: what the first frame left in the textures is under the second's.
                frame(&mut off, &ctx, ppp, Some(120.0), 7.0)
            };
            let (dispatched, drawn) = (one(true), one(false));
            let off_by = |a: &Color32, b: &Color32| (0..4).map(|c| a.to_array()[c].abs_diff(b.to_array()[c])).max().unwrap();
            let worst = dispatched.pixels.iter().zip(&drawn.pixels).map(|(a, b)| off_by(a, b)).max().unwrap();
            let differ = dispatched.pixels.iter().zip(&drawn.pixels).filter(|(a, b)| a != b).count();
            eprintln!("{name}, density {ppp}: {differ} of {} pixels differ, by {worst} of 255 at most", drawn.pixels.len());
            assert!(worst <= 1, "{name}, density {ppp}: {worst}");
        }
    }
}
