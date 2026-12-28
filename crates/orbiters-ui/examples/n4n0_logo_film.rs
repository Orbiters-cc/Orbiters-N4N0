//! The N4N0 mark's animations as strips of frames, at the times and with the pointer the canvas they come from is filmed at, to be
//! put side by side with it: `cargo run -p orbiters-ui --example n4n0_logo_film -- <folder> [light]` writes one PNG per duo, a row
//! for its opening and one for its hover, each frame at 128 and at 36 pixels. With `time` instead of a folder it says how long a
//! frame takes at the sizes the windows draw it (a release build).

use egui::{Color32, ColorImage};
use orbiters_ui::n4n0_logo::{still, Duo};

const W: f32 = 940.0;
const H: f32 = 822.0;

fn mark(w: u32) -> [u32; 2] {
    [w, (w as f32 * H / W).round() as u32]
}

fn at(t: f32) -> [f32; 2] {
    [W * (0.5 + 0.45 * (t * 2.6 - 1.2).sin()), H * (0.5 + 0.35 * (t * 1.7).sin())]
}

/// A moment: its time, and for a hover how far it is up and where the pointer is.
type Shot = (f32, Option<(f32, [f32; 2])>);

fn opening(duo: Duo) -> Vec<Shot> {
    (0..12).map(|i| ((duo.len() * (i as f32 + 0.4) / 11.8).min(duo.len()), None)).collect()
}

fn hover(duo: Duo) -> Vec<Shot> {
    let (comes, goes) = duo.comes_and_goes();
    let stays = [0.03, 0.08, 0.16, 0.3, 0.5, 0.8, 1.2, 1.8].map(|t| (t, Some(((t / comes).min(1.0), at(t)))));
    let leaves = [0.6, 0.25].map(|k| (1.9 + (1.0 - k) * goes, Some((k, at(1.9)))));
    stays.into_iter().chain(leaves).collect()
}

fn put(on: &mut ColorImage, x0: usize, y0: usize, image: &ColorImage) {
    for y in 0..image.size[1] {
        for x in 0..image.size[0] {
            let i = (y0 + y) * on.size[0] + x0 + x;
            on.pixels[i] = on.pixels[i].blend(image.pixels[y * image.size[0] + x]);
        }
    }
}

fn time() {
    for (px, w) in [("36 at 100 %", 36), ("36 at 150 %", 54), ("64 at 150 %", 96), ("128 at 100 %", 128), ("128 at 150 %", 192)] {
        for duo in Duo::ALL {
            let room = w / 2;
            let ms = |shots: &[Shot]| {
                let each: Vec<f64> = shots
                    .iter()
                    .map(|&(t, hover)| {
                        let from = std::time::Instant::now();
                        for _ in 0..20 {
                            std::hint::black_box(still(duo, mark(w), room, Color32::from_rgb(0xe9, 0xe9, 0xf2), t, hover));
                        }
                        from.elapsed().as_secs_f64() * 50.0
                    })
                    .collect();
                (each.iter().sum::<f64>() / each.len() as f64, each.into_iter().fold(0.0, f64::max))
            };
            let steps: Vec<Shot> = (0..30).map(|i| (duo.len() * i as f32 / 30.0, None)).collect();
            let over: Vec<Shot> = (1..30).map(|i| i as f32 / 15.0).map(|t| (t, Some((1.0, at(t))))).collect();
            let (o, h) = (ms(&steps), ms(&over));
            println!("{px}, {duo:?}: opening {:.2} ms a frame ({:.2} at most), hover {:.2} ({:.2})", o.0, o.1, h.0, h.1);
        }
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let to = args.first().ok_or_else(|| anyhow::anyhow!("usage: n4n0_logo_film <folder> [light] | time"))?;
    if to == "time" {
        time();
        return Ok(());
    }
    let light = args.get(1).is_some_and(|a| a == "light");
    let (ink, ground) = if light { (Color32::from_rgb(0x18, 0x18, 0x1b), Color32::from_rgb(0xf4, 0xf4, 0xf6)) } else { (Color32::from_rgb(0xf4, 0xf6, 0xf5), Color32::from_rgb(0x09, 0x0b, 0x0a)) };
    std::fs::create_dir_all(to)?;
    // As the canvas is filmed: 35 % of the mark's width free round it, the small one beside the large one.
    let cell = |w: u32| (w as f32 * 0.35).round() as u32;
    let (big, small) = (mark(128), mark(36));
    let (cw, ch) = ((big[0] + 2 * cell(128) + small[0] + 2 * cell(36)) as usize, (big[1] + 2 * cell(128)) as usize);
    for duo in Duo::ALL {
        let rows = [opening(duo), hover(duo)];
        let mut sheet = ColorImage::filled([cw * 6, ch * 4], ground);
        for (row, shots) in rows.iter().enumerate() {
            for (i, &(t, over)) in shots.iter().enumerate() {
                let (x, y) = (i % 6 * cw, (row * 2 + i / 6) * ch);
                put(&mut sheet, x, y, &still(duo, big, cell(128), ink, t, over));
                let s = still(duo, small, cell(36), ink, t, over);
                put(&mut sheet, x + (big[0] + 2 * cell(128)) as usize, y + (ch - s.size[1]) / 2, &s);
            }
        }
        let path = std::path::Path::new(to).join(format!("{}{}.png", duo.id(), if light { "-light" } else { "" }));
        let mut png = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&path)?), sheet.size[0] as u32, sheet.size[1] as u32);
        png.set_color(png::ColorType::Rgba);
        png.write_header()?.write_image_data(&sheet.pixels.iter().flat_map(|c| c.to_array()).collect::<Vec<u8>>())?;
        println!("{}", path.display());
    }
    Ok(())
}
