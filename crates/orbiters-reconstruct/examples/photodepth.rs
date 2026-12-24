//! What the photos say of a session's recorded depth (orbiters_reconstruct::photodepth), as pictures: per depth frame the
//! nearest keyframe, the depth as recorded and as corrected (near is bright; unknown is blue).
//!
//! ```text
//! cargo run --release --example photodepth -- <session> [<out dir> <every nth frame>]
//! ```

use anyhow::Context as _;
use orbiters_reconstruct::{photodepth, prepare, train};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let session = PathBuf::from(args.first().context("usage: photodepth <session> [<out dir> <every nth>]")?);
    let mut prepared = prepare::prepare(&session, &prepare::Options { photos: None, ..Default::default() }, |_| {})?;
    let data = &mut prepared.data;
    let before: Vec<_> = data.depth_views.iter().map(|d| (d.depth.clone(), d.unknown.clone())).collect();
    let whole: Vec<_> = data.views.iter().map(|v| v.image.clone()).collect();
    let held_out = train::held_out_views(data, train::Settings::default().hold_out_every);
    println!("{:?}", photodepth::apply(data, &held_out, &photodepth::Params::default()));
    let (Some(out), every) = (args.get(1).map(PathBuf::from), args.get(2).map_or(Ok(10), |n| n.parse::<usize>())?) else { return Ok(()) };
    std::fs::create_dir_all(&out)?;
    // The keyframes most was left out of, a third as large, what was left out in red, what was painted as it is trained on.
    let left = |k: usize| whole[k].iter().zip(&data.views[k].image).filter(|(a, b)| a != b).count();
    let mut most: Vec<(usize, usize)> = (0..whole.len()).map(|k| (left(k), k)).filter(|q| q.0 > 0).collect();
    most.sort_by(|a, b| b.cmp(a));
    for &(_, k) in most.iter().step_by(most.len().div_ceil(8).max(1)) {
        let (w, h) = (data.width as usize / 3, data.height as usize / 3);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for i in (0..w * h).map(|i| i / w * 3 * data.width as usize + i % w * 3) {
            let p = whole[k][i];
            let c = [p as u8, (p >> 8) as u8, (p >> 16) as u8];
            let now = data.views[k].image[i];
            rgb.extend(if p == now { c } else if now >> 24 == 0 { [c[0] / 2 + 127, c[1] / 2, c[2] / 2] } else { [now as u8, (now >> 8) as u8, (now >> 16) as u8] });
        }
        let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(out.join(format!("out-{k:04}.png")))?), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.write_header()?.write_image_data(&rgb)?;
    }
    // (A session without depth has none from before.)
    let before: Vec<_> = if before.len() == data.depth_views.len() { before } else { data.depth_views.iter().map(|d| (vec![0.0; d.depth.len()], Default::default())).collect() };
    for (k, d) in data.depth_views.iter().enumerate().step_by(every) {
        let (gw, gh) = (d.grid.width as usize, d.grid.height as usize);
        let far = |v: &orbiters_reconstruct::dataset::View| (0..3).map(|a| (v.camera.position()[a] - d.camera.position()[a]).powi(2)).sum::<f32>();
        let v = data.views.iter().min_by(|a, b| (far(a) + (a.game_time - d.game_time).abs()).total_cmp(&(far(b) + (b.game_time - d.game_time).abs()))).context("a keyframe")?;
        let (w, h) = (gw * 3, gh * 2);
        let mut rgb = vec![0u8; w * h * 3];
        let shade = |z: f32, unknown: bool| if unknown { [30, 30, 160] } else if z <= 0.0 { [0, 0, 0] } else { [(255.0 / (1.0 + 0.35 * z)) as u8; 3] };
        for y in 0..h {
            for x in 0..gw {
                let i = y / 2 * gw + x;
                let p = d.grid.pixels[i];
                let photo = v.image[p[1].max(0.0) as usize * data.width as usize + p[0].max(0.0) as usize];
                let after = if (d.depth[i] - before[k].0[i]).abs() > 1e-6 { let s = shade(d.depth[i], false)[0]; [s / 2, s, s / 2] } else { shade(d.depth[i], d.is_unknown(i)) };
                let after = if d.is_unknown(i) && !before[k].1.contains(i) { [200, 40, 40] } else { after };
                for (c, px) in [[photo as u8, (photo >> 8) as u8, (photo >> 16) as u8], shade(before[k].0[i], before[k].1.contains(i)), after].into_iter().enumerate() {
                    let at = (y * w + c * gw + x) * 3;
                    rgb[at..at + 3].copy_from_slice(&px);
                }
            }
        }
        let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(out.join(format!("{k:04}.png")))?), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.write_header()?.write_image_data(&rgb)?;
    }
    Ok(())
}
