//! Held-out metrics: for lab experiments, and for whether more training made a result better (`--improve`).

/// Held-out metrics of one render: PSNR over scene pixels, PSNR without the worst tenth of pixels (dynamic content
/// no static model can predict), and SSIM (11×11 Gaussian window, σ 1.5, over scene pixels).
pub fn metrics(img: &[[f32; 4]], truth: &[u32], mask: &[f32], w: usize, h: usize) -> (f64, f64, f64) {
    let ch = |p: u32, c: usize| ((p >> (8 * c)) & 255) as f32 / 255.0;
    let mut se: Vec<f64> = Vec::with_capacity(w * h);
    for k in 0..w * h {
        if mask[k] < 0.5 {
            continue;
        }
        let e: f64 = (0..3).map(|c| ((img[k][c].clamp(0.0, 1.0) - ch(truth[k], c)) as f64).powi(2)).sum::<f64>() / 3.0;
        se.push(e);
    }
    let psnr = |v: &[f64]| 10.0 * (1.0 / (v.iter().sum::<f64>() / v.len().max(1) as f64).max(1e-10)).log10();
    let full = psnr(&se);
    se.sort_by(f64::total_cmp);
    let trimmed = psnr(&se[..se.len() * 9 / 10]);
    // Separable Gaussian SSIM per channel.
    let g: Vec<f32> = {
        let v: Vec<f32> = (0..11).map(|i| (-(((i as f32) - 5.0).powi(2)) / 4.5).exp()).collect();
        let s: f32 = v.iter().sum();
        v.iter().map(|x| x / s).collect()
    };
    let blur = |src: &[f32]| -> Vec<f32> {
        let mut tmp = vec![0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut a = 0.0;
                for (t, gw) in g.iter().enumerate() {
                    let xx = x as i64 + t as i64 - 5;
                    if xx >= 0 && (xx as usize) < w {
                        a += gw * src[y * w + xx as usize];
                    }
                }
                tmp[y * w + x] = a;
            }
        }
        let mut out = vec![0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut a = 0.0;
                for (t, gw) in g.iter().enumerate() {
                    let yy = y as i64 + t as i64 - 5;
                    if yy >= 0 && (yy as usize) < h {
                        a += gw * tmp[yy as usize * w + x];
                    }
                }
                out[y * w + x] = a;
            }
        }
        out
    };
    let (mut ssim_sum, mut count) = (0f64, 0f64);
    for c in [0usize, 1, 2] {
        let x: Vec<f32> = img.iter().zip(mask).map(|(p, m)| if *m > 0.5 { p[c].clamp(0.0, 1.0) } else { 0.0 }).collect();
        let y: Vec<f32> = truth.iter().zip(mask).map(|(t, m)| if *m > 0.5 { ch(*t, c) } else { 0.0 }).collect();
        let mx = blur(&x);
        let my = blur(&y);
        let xx = blur(&x.iter().map(|v| v * v).collect::<Vec<_>>());
        let yy = blur(&y.iter().map(|v| v * v).collect::<Vec<_>>());
        let xy = blur(&x.iter().zip(&y).map(|(a, b)| a * b).collect::<Vec<_>>());
        for k in 0..w * h {
            if mask[k] < 0.5 {
                continue;
            }
            let (c1, c2) = (0.0001f32, 0.0009f32);
            let s = (2.0 * mx[k] * my[k] + c1) * (2.0 * (xy[k] - mx[k] * my[k]) + c2) / ((mx[k] * mx[k] + my[k] * my[k] + c1) * ((xx[k] - mx[k] * mx[k]) + (yy[k] - my[k] * my[k]) + c2));
            ssim_sum += s as f64;
            count += 1.0;
        }
    }
    (full, trimmed, ssim_sum / count.max(1.0))
}

/// Side of a place [`detail`] measures, pixels.
const PLACE: usize = 60;

/// The fine detail of an image, place by place ([`PLACE`] pixels square, row by row): the mean distance (0 to 1) of its
/// brightness from the same blurred (σ 2), both at half size. Negative where a place is not all scene.
pub fn detail(pixel: impl Fn(usize) -> [f32; 3], mask: &[f32], w: usize, h: usize) -> Vec<f32> {
    let (hw, hh, side) = (w / 2, h / 2, PLACE / 2);
    let mut grey = vec![0f32; hw * hh];
    let mut out = vec![false; hw * hh];
    for y in 0..hh {
        for x in 0..hw {
            for k in [0, 1, w, w + 1].map(|d| 2 * y * w + 2 * x + d) {
                let [r, g, b] = pixel(k).map(|v| v.clamp(0.0, 1.0));
                grey[y * hw + x] += (0.299 * r + 0.587 * g + 0.114 * b) / 4.0;
                out[y * hw + x] |= mask[k] < 0.5;
            }
        }
    }
    let g: Vec<f32> = (-6..=6).map(|i| (-((i * i) as f32) / 8.0).exp()).collect();
    let sum: f32 = g.iter().sum();
    // (At the borders the last pixel goes on.)
    let along = |src: &[f32], dx: i64, dy: i64| -> Vec<f32> {
        let at = |x: i64, y: i64| src[y.clamp(0, hh as i64 - 1) as usize * hw + x.clamp(0, hw as i64 - 1) as usize];
        (0..hw * hh).map(|k| g.iter().zip(-6i64..).map(|(v, t)| v * at((k % hw) as i64 + dx * t, (k / hw) as i64 + dy * t)).sum::<f32>() / sum).collect()
    };
    let soft = along(&along(&grey, 1, 0), 0, 1);
    let mut places = Vec::new();
    for top in (0..hh / side).map(|r| r * side) {
        for left in (0..hw / side).map(|c| c * side) {
            let cells = || (top..top + side).flat_map(move |y| (left..left + side).map(move |x| y * hw + x));
            places.push(if cells().any(|k| out[k]) { -1.0 } else { cells().map(|k| (grey[k] - soft[k]).abs()).sum::<f32>() / (side * side) as f32 });
        }
    }
    places
}

/// The share of a view's places with some detail in the photo that `old` showed and `new` lost half of or more ([`detail`] of
/// each).
pub fn softer(photo: &[f32], old: &[f32], new: &[f32]) -> f32 {
    /// Less than this in the photo is a plain place: nothing to lose.
    const SOME: f32 = 0.3 / 255.0;
    let (mut lost, mut all) = (0usize, 0usize);
    for ((p, a), b) in photo.iter().zip(old).zip(new).filter(|((p, _), _)| **p > SOME) {
        let (a, b) = ((a / p).min(1.0), (b / p).min(1.0));
        all += 1;
        lost += usize::from(a > 0.5 && b < a * 0.5);
    }
    lost as f32 / all.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dark floor of planks beside a bright plain wall: blurred, it is seen; a little noise is not.
    #[test]
    fn a_dark_floor_gone_soft_is_seen() {
        let (w, h) = (480, 240);
        let mask = vec![1.0; w * h];
        let floor = |plank: f32| move |k: usize| if k % w < w / 2 { [0.06 + if (k / w) % 12 < 2 { -plank } else { 0.0 }; 3] } else { [0.9; 3] };
        let photo = detail(floor(0.03), &mask, w, h);
        assert_eq!(photo.len(), 8 * 4);
        let of = |plank| detail(floor(plank), &mask, w, h);
        assert_eq!(softer(&photo, &of(0.03), &of(0.028)), 0.0);
        // Every place of planks alone, three a row; the two at the wall keep its edge, and the plain wall has nothing to lose.
        assert_eq!(softer(&photo, &of(0.03), &of(0.005)), 3.0 / 5.0);
        assert_eq!(softer(&photo, &of(0.005), &of(0.03)), 0.0, "sharper is no loss");
        let mut hidden = mask.clone();
        hidden[0] = 0.0;
        assert!(detail(floor(0.03), &hidden, w, h)[0] < 0.0);
    }
}
