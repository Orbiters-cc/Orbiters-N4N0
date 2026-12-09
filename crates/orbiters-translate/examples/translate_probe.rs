//! What the text reader makes of a flat picture, step by step (batch 1209, translation coverage): the detector's boxes, each
//! box's raw read with its letters, the runs a read is cut into, and which of them would be sent to the translator.
//! `cargo run --example translate_probe -- <picture.png> [--detail 960] [--target en] [--out boxes.png] [--zoom] [--desk]`.
//! Reads the models where `ORBITERS_TRANSLATE_MODELS` says (read only); needs `ORBITERS_ONNXRUNTIME`.

use orbiters_translate::ocr::{det_size, DetInput, TextBox};
use orbiters_translate::picture::Picture;
use orbiters_translate::pipeline::{Engine, Look};
use orbiters_translate::place::Pair;
use orbiters_translate::view_track::{Lens, Pose, FOV_DEFAULT_DEG};
use std::path::PathBuf;
use std::time::Instant;

fn outline(p: &mut Picture, b: &TextBox, colour: [u8; 3]) {
    for k in 0..4 {
        let (a, c) = (b.corners[k], b.corners[(k + 1) % 4]);
        let n = ((c[0] - a[0]).hypot(c[1] - a[1]).ceil() as usize).max(1);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let (x, y) = ((a[0] + (c[0] - a[0]) * t) as i64, (a[1] + (c[1] - a[1]) * t) as i64);
            if x >= 0 && y >= 0 && (x as u32) < p.width && (y as u32) < p.height {
                let i = ((y as u32 * p.width + x as u32) * 4) as usize;
                p.rgba[i..i + 3].copy_from_slice(&colour);
            }
        }
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = PathBuf::from(args.first().expect("a picture"));
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let detail: u32 = opt("--detail").map_or(960, |v| v.parse().unwrap());
    let target = opt("--target").unwrap_or_else(|| "en".into());
    let picture = Picture::load_png(&file)?;
    let size = [picture.width, picture.height];
    let mut engine = Engine::load(2)?;
    engine.detail = detail;
    let rgba = picture.view();
    // `--desk`: the part the desktop reads of VRChat's window, and its zoom about its middle every other look.
    let desk = args.iter().any(|a| a == "--desk");
    let area = if desk { [size[0] * 2 / 100, size[1] * 7 / 100, size[0] * 96 / 100, size[1] * 89 / 100] } else { [0, 0, size[0], size[1]] };
    // The detector alone, then the reader on its boxes, as `Engine::read` runs them.
    let t = Instant::now();
    let boxes = engine.detector.detect(&DetInput { picture: rgba, area, size: det_size(area, detail), hidden: &[] })?;
    let det_ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let raw = engine.main.read(rgba, &boxes)?;
    let rec_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!("detector input {:?}: {} boxes in {det_ms:.0} ms, read in {rec_ms:.0} ms", det_size(area, detail), boxes.len());
    let mut sorted: Vec<_> = raw.iter().collect();
    sorted.sort_by(|a, b| a.boxed.centre()[1].total_cmp(&b.boxed.centre()[1]).then(a.boxed.centre()[0].total_cmp(&b.boxed.centre()[0])));
    for l in &sorted {
        let c = l.boxed.centre();
        println!("BOX [{:.0},{:.0}] {:.0}x{:.0} det {:.2} rec {:.2} {:?}", c[0], c[1], l.boxed.length(), l.boxed.thickness(), l.boxed.score, l.confidence, l.text);
        let letters: Vec<String> = l.glyphs.iter().map(|(t, s, p)| format!("{t}@{:.2}-{:.2}:{:.2}", s[0], s[1], p)).collect();
        println!("    letters {}", letters.join(" "));
        for r in orbiters_translate::runs::split_seen(l, rgba) {
            let need = orbiters_translate::language::needs_translating(&r.text, &target, &[]);
            println!("    run {:?} conf {:.2} {}", r.text, r.confidence, if need { "TRANSLATE" } else { "left" });
        }
    }
    let v = Lens::new(size, FOV_DEFAULT_DEG).view(Pose::default());
    let zoom = (desk || args.iter().any(|a| a == "--zoom")).then(|| {
        let side = 960.min(area[2]).min(area[3]);
        [size[0] / 2 - side / 2, size[1] / 2 - side / 2, side, side]
    });
    let look = Look { pair: Pair { pictures: [rgba, rgba], from: [[0, 0]; 2], views: [v, v] }, area, shown: &[], zoom };
    // What measuring the letters' strokes costs a look (batch 1209), against the whole read: medians of five.
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let ink_ms = median((0..5).map(|_| {
        let t = Instant::now();
        let n: usize = boxes.iter().map(|b| orbiters_translate::runs::lines_measured(rgba, b).len()).sum();
        std::hint::black_box(n);
        t.elapsed().as_secs_f64() * 1000.0
    }).collect());
    let mut last = None;
    let read_ms = median((0..5).map(|_| {
        let t = Instant::now();
        last = Some(engine.read(&look).unwrap());
        t.elapsed().as_secs_f64() * 1000.0
    }).collect());
    let (read, timings) = last.unwrap();
    println!("Engine::read median {read_ms:.0} ms ({timings:?}); measuring the strokes of {} boxes {ink_ms:.1} ms", boxes.len());
    let mut out = picture.clone();
    for b in &boxes {
        outline(&mut out, b, [255, 40, 40]);
    }
    for l in &read.complete {
        let need = orbiters_translate::language::needs_translating(&l.text, &target, &[]);
        println!("LINE {:?} conf {:.2} {} box [{:.0},{:.0}] {:.0}x{:.0}", l.text, l.confidence, if need { "TRANSLATE" } else { "left" }, l.boxed.centre()[0], l.boxed.centre()[1], l.boxed.length(), l.boxed.thickness());
        outline(&mut out, &l.boxed, if need { [40, 255, 40] } else { [60, 120, 255] });
    }
    for b in &read.clipped {
        outline(&mut out, b, [255, 0, 255]);
    }
    if let Some(o) = opt("--out") {
        out.save_png(&PathBuf::from(o))?;
    }
    Ok(())
}
