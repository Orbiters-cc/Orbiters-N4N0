//! Points that fill the shapes some fireworks draw: 2027, N4N0's mark, a heart, a paw. Evenly, for any number of the first ones of each.

/// Points of each shape.
pub const POINTS: usize = 2048;

type P = [f32; 2];

enum Piece {
    /// Closed outlines, filled even-odd; which part of the shape it is.
    Fill(f32, Vec<Vec<P>>),
    /// A line this wide to either side.
    Line(f32, Vec<P>, f32),
}

fn to_line(p: P, a: P, b: P) -> f32 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9)).clamp(0.0, 1.0);
    (ap[0] - ab[0] * t).hypot(ap[1] - ab[1] * t)
}

impl Piece {
    /// How deep inside it a point is; none outside.
    fn depth(&self, p: P) -> Option<f32> {
        match self {
            Piece::Line(_, line, half) => {
                let d = line.windows(2).map(|w| to_line(p, w[0], w[1])).fold(f32::MAX, f32::min);
                (d < *half).then(|| (half - d) / half)
            }
            Piece::Fill(_, outlines) => {
                let (mut inside, mut near) = (false, f32::MAX);
                for o in outlines {
                    for i in 0..o.len() {
                        let (a, b) = (o[i], o[(i + 1) % o.len()]);
                        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
                            inside = !inside;
                        }
                        near = near.min(to_line(p, a, b));
                    }
                }
                inside.then_some((near / 0.12).min(1.0))
            }
        }
    }
    fn part(&self) -> f32 {
        match self {
            Piece::Fill(n, _) | Piece::Line(n, ..) => *n,
        }
    }
}

fn arc(c: P, r: P, from: f32, to: f32, n: usize) -> Vec<P> {
    (0..=n).map(|i| (from + (to - from) * i as f32 / n as f32).to_radians()).map(|a| [c[0] + r[0] * a.cos(), c[1] + r[1] * a.sin()]).collect()
}

/// A letter or digit as lines in a box from 0 to 1, y up.
fn letter(c: char) -> Vec<Vec<P>> {
    let line = |v: &[(f32, f32)]| v.iter().map(|p| [p.0, p.1]).collect::<Vec<P>>();
    match c {
        '2' => vec![arc([0.5, 0.72], [0.46, 0.28], 170.0, -35.0, 16).into_iter().chain(line(&[(0.03, 0.0), (1.0, 0.0)])).collect()],
        '1' => vec![line(&[(0.18, 0.76), (0.55, 1.0), (0.55, 0.0)])],
        '3' => vec![[arc([0.48, 0.74], [0.42, 0.26], 150.0, -80.0, 12), arc([0.48, 0.27], [0.47, 0.27], 80.0, -150.0, 14)].concat()],
        '0' => vec![arc([0.5, 0.5], [0.46, 0.5], 0.0, 360.0, 28)],
        '7' => vec![line(&[(0.0, 1.0), (1.0, 1.0), (0.32, 0.0)])],
        'H' => vec![line(&[(0.0, 0.0), (0.0, 1.0)]), line(&[(1.0, 0.0), (1.0, 1.0)]), line(&[(0.0, 0.5), (1.0, 0.5)])],
        'A' => vec![line(&[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]), line(&[(0.2, 0.36), (0.8, 0.36)])],
        'P' => vec![[line(&[(0.0, 0.0), (0.0, 1.0), (0.55, 1.0)]), arc([0.55, 0.73], [0.42, 0.27], 90.0, -90.0, 10), line(&[(0.0, 0.46)])].concat()],
        'R' => vec![[line(&[(0.0, 0.0), (0.0, 1.0), (0.55, 1.0)]), arc([0.55, 0.73], [0.42, 0.27], 90.0, -90.0, 10), line(&[(0.0, 0.46)])].concat(), line(&[(0.5, 0.46), (1.0, 0.0)])],
        'Y' => vec![line(&[(0.0, 1.0), (0.5, 0.5), (1.0, 1.0)]), line(&[(0.5, 0.5), (0.5, 0.0)])],
        'N' => vec![line(&[(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)])],
        'E' => vec![line(&[(1.0, 1.0), (0.0, 1.0), (0.0, 0.0), (1.0, 0.0)]), line(&[(0.0, 0.5), (0.8, 0.5)])],
        'W' => vec![line(&[(0.0, 1.0), (0.25, 0.0), (0.5, 0.75), (0.75, 0.0), (1.0, 1.0)])],
        _ => vec![],
    }
}

fn words(rows: &[(&str, f32)], wide: f32, tall: f32, gap: f32, half: f32) -> Vec<Piece> {
    let mut all = Vec::new();
    let mut part = 0.0;
    for (text, y) in rows {
        let n = text.chars().count() as f32;
        let start = -(n * wide + (n - 1.0) * gap) * 0.5;
        for (i, c) in text.chars().enumerate() {
            let x = start + i as f32 * (wide + gap);
            for l in letter(c) {
                all.push(Piece::Line(part, l.iter().map(|p| [x + p[0] * wide, y + (p[1] - 0.5) * tall]).collect(), half));
            }
            part += 1.0;
        }
    }
    all
}

/// N4N0's glyph (`orbiters-ui/src/n4n0_logo`), in its view box of 940 by 822.
const MARK: &[(f32, &[&[P]])] = &[
    (3.0, &[
        &[[513.0, 455.5], [939.5, 455.5], [939.5, 821.5], [513.0, 821.5]],
        &[[857.0, 528.231], [597.0, 528.231], [597.0, 635.45], [857.0, 569.054]],
        &[[597.0, 742.669], [857.0, 742.669], [857.0, 655.862], [597.0, 717.331]],
    ]),
    (2.0, &[&[[0.5, 821.5], [0.5, 455.5], [192.0, 455.5], [407.0, 761.0], [407.0, 821.5], [338.0, 821.5], [161.5, 559.5], [82.5, 559.5], [82.5, 821.5]], &[[407.0, 455.5], [407.0, 616.5], [302.5, 455.5]]]),
    (0.0, &[&[[0.5, 366.5], [0.5, 0.5], [192.0, 0.5], [407.0, 306.0], [407.0, 366.5], [338.0, 366.5], [161.5, 104.5], [82.5, 104.5], [82.5, 366.5]], &[[407.0, 0.5], [407.0, 161.5], [302.5, 0.5]]]),
    (1.0, &[
        &[[513.0, 366.5], [513.0, 138.0], [615.5, 0.5], [832.0, 0.5], [832.0, 245.5], [939.5, 245.5], [939.5, 326.5], [832.0, 326.5], [832.0, 366.5], [751.5, 366.5], [751.5, 326.5], [597.0, 326.5], [597.0, 366.5]],
        &[[597.0, 245.5], [751.5, 245.5], [751.5, 82.5], [657.5, 82.5], [597.0, 161.5]],
    ]),
];

fn mirrored(half: &[P]) -> Vec<P> {
    half.iter().copied().chain(half.iter().rev().map(|p| [-p[0], p[1]])).collect()
}

fn pieces(which: usize) -> Vec<Piece> {
    let ring = |part, c: P, r: P, tilt: f32| {
        let (s, k) = tilt.to_radians().sin_cos();
        let o = arc([0.0, 0.0], r, 0.0, 360.0, 28).iter().map(|p| [c[0] + p[0] * k - p[1] * s, c[1] + p[0] * s + p[1] * k]).collect();
        Piece::Fill(part, vec![o])
    };
    match which {
        // 2027
        0 => words(&[("2027", 0.0)], 0.38, 0.72, 0.14, 0.042),
        1 => MARK.iter().map(|(n, o)| Piece::Fill(*n, o.iter().map(|o| o.iter().map(|p| [(p[0] - 470.0) / 470.0, (411.0 - p[1]) / 470.0]).collect()).collect())).collect(),
        // Heart
        2 => {
            let o = (0..64).map(|i| i as f32 / 64.0 * std::f32::consts::TAU).map(|a| [a.sin().powi(3) * 0.98, (13.0 * a.cos() - 5.0 * (2.0 * a).cos() - 2.0 * (3.0 * a).cos() - (4.0 * a).cos()) / 16.5 + 0.08]).collect();
            vec![Piece::Fill(0.0, vec![o])]
        }
        // Star
        3 => {
            let o = (0..10).map(|i| (90.0 + 36.0 * i as f32).to_radians()).enumerate().map(|(i, a)| (if i % 2 == 0 { 1.0 } else { 0.42 }, a)).map(|(r, a)| [r * a.cos(), r * a.sin()]).collect();
            vec![Piece::Fill(0.0, vec![o])]
        }
        // Paw
        4 => {
            let pad = mirrored(&[[0.0, 0.02], [0.2, -0.02], [0.34, -0.16], [0.52, -0.36], [0.56, -0.58], [0.46, -0.76], [0.26, -0.78], [0.0, -0.7]]);
            vec![Piece::Fill(0.0, vec![pad]), ring(1.0, [-0.7, -0.02], [0.17, 0.25], 28.0), ring(2.0, [-0.28, 0.46], [0.19, 0.3], 10.0), ring(3.0, [0.28, 0.46], [0.19, 0.3], -10.0), ring(4.0, [0.7, -0.02], [0.17, 0.25], -28.0)]
        }
        // A VR headset, seen from ahead: the visor with two lights, and its strap
        5 => {
            let visor = mirrored(&[[0.0, 0.36], [0.66, 0.36], [0.82, 0.28], [0.88, 0.1], [0.86, -0.2], [0.76, -0.38], [0.55, -0.44], [0.3, -0.42], [0.17, -0.26], [0.08, -0.2], [0.0, -0.19]]);
            let eye = |x: f32| arc([x, 0.04], [0.15, 0.15], 0.0, 360.0, 18);
            vec![Piece::Fill(0.0, vec![visor, eye(-0.42), eye(0.42)]), Piece::Line(1.0, arc([0.0, 0.3], [0.86, 0.5], 12.0, 168.0, 18), 0.05), Piece::Line(2.0, vec![[0.0, 0.42], [0.0, 0.78]], 0.05)]
        }
        // A bird with its wings up, its tail long
        6 => {
            let wing = [[0.0, 0.3], [0.1, 0.2], [0.24, 0.3], [0.42, 0.56], [0.62, 0.78], [0.99, 0.94], [0.86, 0.72], [0.97, 0.68], [0.8, 0.5], [0.9, 0.42], [0.68, 0.3], [0.76, 0.2], [0.52, 0.12], [0.56, 0.0], [0.32, -0.02], [0.14, -0.16], [0.1, -0.3], [0.24, -0.62], [0.36, -0.7], [0.2, -0.74], [0.1, -0.6], [0.05, -0.52], [0.0, -1.0]];
            vec![Piece::Fill(0.0, vec![mirrored(&wing)]), ring(1.0, [0.0, 0.42], [0.09, 0.12], 0.0), Piece::Line(2.0, vec![[0.0, 0.54], [-0.06, 0.68]], 0.02), Piece::Line(2.0, vec![[0.0, 0.54], [0.06, 0.68]], 0.02)]
        }
        // Butterfly
        7 => {
            let up = |s: f32| [[0.04, 0.06], [0.16, 0.34], [0.42, 0.66], [0.74, 0.82], [0.95, 0.72], [0.96, 0.48], [0.8, 0.22], [0.5, 0.06], [0.2, 0.0]].map(|p| [p[0] * s, p[1]]).to_vec();
            let low = |s: f32| [[0.05, -0.03], [0.34, -0.03], [0.6, -0.14], [0.7, -0.36], [0.58, -0.62], [0.38, -0.7], [0.2, -0.5], [0.08, -0.24]].map(|p| [p[0] * s, p[1]]).to_vec();
            vec![Piece::Fill(0.0, vec![up(1.0)]), Piece::Fill(1.0, vec![up(-1.0)]), Piece::Fill(2.0, vec![low(1.0)]), Piece::Fill(3.0, vec![low(-1.0)]), Piece::Line(4.0, vec![[0.0, 0.2], [0.0, -0.42]], 0.035), Piece::Line(4.0, vec![[0.0, 0.2], [0.14, 0.46]], 0.012), Piece::Line(4.0, vec![[0.0, 0.2], [-0.14, 0.46]], 0.012)]
        }
        // A cat's face
        8 => {
            let face = mirrored(&[[0.0, 0.42], [0.26, 0.4], [0.44, 0.6], [0.66, 0.92], [0.78, 0.44], [0.86, 0.06], [0.76, -0.34], [0.46, -0.64], [0.0, -0.74]]);
            let eye = |x: f32| arc([x, 0.0], [0.13, 0.17], 0.0, 360.0, 16);
            let nose = vec![[-0.08, -0.26], [0.08, -0.26], [0.0, -0.36]];
            vec![Piece::Fill(0.0, vec![face, eye(-0.36), eye(0.36), nose])]
        }
        // 3, 2 and 1, each as large as the shape
        10 => words(&[("3", 0.0)], 1.05, 1.8, 0.0, 0.11),
        11 => words(&[("2", 0.0)], 1.05, 1.8, 0.0, 0.11),
        12 => words(&[("1", 0.0)], 1.05, 1.8, 0.0, 0.11),
        _ => words(&[("HAPPY", 0.46), ("NEW", 0.0), ("YEAR", -0.46)], 0.27, 0.32, 0.1, 0.03),
    }
}

/// How many there are.
pub const SHAPES: usize = 14;
/// The one that is a line and not an area: 2027 as a hand writes it, its points in the order they are written.
const WRITING: usize = 13;

fn halton(mut i: usize, base: usize) -> f32 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

/// All of them, one after the other: x, y, the part, and 1 on the edge to 0 deep inside.
pub fn points() -> Vec<[f32; 4]> {
    let mut all = Vec::with_capacity(SHAPES * POINTS);
    for which in 0..SHAPES {
        if which == WRITING {
            all.extend(written());
            continue;
        }
        let pieces = pieces(which);
        let (mut n, mut i) = (0, 1);
        while n < POINTS {
            let p = [halton(i, 2) * 2.0 - 1.0, halton(i, 3) * 2.0 - 1.0];
            i += 1;
            if let Some((part, d)) = pieces.iter().find_map(|q| q.depth(p).map(|d| (q.part(), d))) {
                all.push([p[0], p[1], part, 1.0 - d]);
                n += 1;
            }
            assert!(i < 400_000, "a shape with nothing in it");
        }
    }
    all
}

/// 2027 written: evenly along the pen's way; `w` 1 while the pen is down, 0 on its way to the next digit.
fn written() -> Vec<[f32; 4]> {
    let mut way: Vec<([f32; 2], f32, f32)> = Vec::new();
    for (n, c) in "2027".chars().enumerate() {
        let x = -1.0 + n as f32 * 0.54;
        for (i, p) in letter(c).concat().into_iter().enumerate() {
            // (A nought is begun at its top.)
            let p = if c == '0' { [1.0 - p[1], p[0]].map(|v| v.clamp(0.0, 1.0)) } else { p };
            way.push(([x + p[0] * 0.38, (p[1] - 0.5) * 0.8], n as f32, if i == 0 { 0.0 } else { 1.0 }));
        }
    }
    let far = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let whole: f32 = way.windows(2).map(|w| far(w[0].0, w[1].0)).sum();
    let (mut at, mut k) = (0.0, 0);
    (0..POINTS)
        .map(|i| {
            let want = whole * i as f32 / POINTS as f32;
            while k + 2 < way.len() && at + far(way[k].0, way[k + 1].0) < want {
                at += far(way[k].0, way[k + 1].0);
                k += 1;
            }
            let (a, b) = (way[k], way[k + 1]);
            let t = ((want - at) / far(a.0, b.0).max(1e-6)).clamp(0.0, 1.0);
            [a.0[0] + (b.0[0] - a.0[0]) * t, a.0[1] + (b.0[1] - a.0[1]) * t, b.1, b.2]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_shape_is_filled() {
        let all = super::points();
        assert_eq!(all.len(), super::SHAPES * super::POINTS);
        for s in all.chunks(super::POINTS) {
            let wide = s.iter().map(|p| p[0]).fold(f32::MIN, f32::max) - s.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
            assert!(wide > 0.35 && s.iter().all(|p| p.iter().all(|v| v.is_finite())), "{wide}");
        }
    }
}
