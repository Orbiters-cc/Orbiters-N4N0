//! What a thanks message says, drawn: a word and three lines, laid out on a plane 1 m before the user, each with as many places evenly spread in its
//! letters as there are sparks. The letters come from whoever has fonts ([`Face`]); nothing here knows a language or places a letter by hand.

/// Sparks that make the word and then the lines: each text has so many places.
pub const PLACES: usize = 24_000;
/// The part of the plane that letters can stand on, centimetres; a centimetre is so many dots of their picture: a corner is as sharp as one of them, a third
/// of what a headset shows at a metre.
pub const WIDE: f32 = 92.0;
pub const HIGH: f32 = 52.0;
const DOTS: f32 = 30.0;
/// The picture knows how far a letter's edge is up to so many centimetres.
pub const RANGE: f32 = 0.4;
/// The lowest that letters of the lines may be, degrees from the foot to the top of an H or of a sign, at a metre.
pub const LOWEST: f32 = 1.2;

/// A letter as a font draws it: how much of each dot it covers, and where its picture lies from the pen on the line (`left`, and `top` above the line).
#[derive(Clone, Default)]
pub struct Drawn {
    pub wide: usize,
    pub high: usize,
    pub left: f32,
    pub top: f32,
    pub covers: Vec<u8>,
}

/// Where the letters come from: strong ones, of the language that is asked for.
pub trait Face {
    /// How far the pen goes on after `c`, letters `size` dots high.
    fn step(&self, c: char, size: f32) -> f32;
    fn letter(&self, c: char, size: f32) -> Drawn;
}

/// The message in a language. A no-break space keeps two pieces in one row; a zero-width space is a good place to break one where there are no spaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub word: &'static str,
    pub lines: [&'static str; 3],
}

/// A text of the message as it came out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fit {
    /// Degrees at a metre: how high a capital or a sign is, how wide and high the whole text.
    pub letter: f32,
    pub wide: f32,
    pub high: f32,
    pub rows: usize,
}

/// A message drawn, ready for the graphics card.
pub struct Words {
    /// Its places, as `words.wgsl` reads them.
    pub data: Vec<[f32; 4]>,
    /// How far from an edge (word, lines), and how much dark breath (word, lines).
    pub picture: Vec<u8>,
    pub size: [u32; 2],
    pub fit: [Fit; 2],
}

/// One letter on the plane: its middle and its reach in centimetres, y up.
struct Letter {
    mid: [f32; 2],
    reach: [f32; 2],
    row: usize,
    line: usize,
    mark: u8,
}
struct Sheet {
    w: usize,
    h: usize,
    covers: Vec<u8>,
    /// Which letter a dot belongs to.
    of: Vec<u16>,
    letters: Vec<Letter>,
    rows: usize,
}

const NO_BREAK: char = '\u{a0}';
const MAY_BREAK: char = '\u{200b}';

fn step(face: &dyn Face, c: char, size: f32) -> f32 {
    match c {
        MAY_BREAK => 0.0,
        NO_BREAK => face.step(' ', size),
        c => face.step(c, size),
    }
}
fn width(face: &dyn Face, s: &str, size: f32) -> f32 {
    s.chars().map(|c| step(face, c, size)).sum()
}
/// `line` in as few rows as fit in `room`, all about as wide as each other.
fn wrap(face: &dyn Face, line: &str, size: f32, room: f32) -> Vec<String> {
    let mut parts = vec![String::new()];
    for c in line.chars() {
        parts.last_mut().expect("one").push(c);
        if c == ' ' || c == MAY_BREAK {
            parts.push(String::new());
        }
    }
    let wide = |a: usize, b: usize| width(face, parts[a..b].concat().trim_end(), size);
    let n = parts.len();
    // The narrowest `room` that needs no more rows than the whole one does.
    let rows = |room: f32| {
        let (mut out, mut from) = (Vec::new(), 0);
        for k in 1..=n {
            if k > from + 1 && wide(from, k) > room {
                out.push((from, k - 1));
                from = k - 1;
            }
        }
        out.push((from, n));
        out
    };
    let least = rows(room).len();
    let (mut low, mut high) = (0.0, room);
    for _ in 0..14 {
        let mid = (low + high) * 0.5;
        if rows(mid).len() > least || rows(mid).iter().any(|r| wide(r.0, r.1) > room) {
            low = mid;
        } else {
            high = mid;
        }
    }
    rows(high).into_iter().map(|(a, b)| parts[a..b].concat().trim_end().to_string()).collect()
}

/// Rows of text drawn round the middle of the plane: (text, letter size in dots, foot of the row below the text's top in dots, which line).
fn drawn(face: &dyn Face, rows: &[(String, f32, f32, usize)]) -> Sheet {
    let (w, h) = ((WIDE * DOTS) as usize, (HIGH * DOTS) as usize);
    let mut s = Sheet { w, h, covers: vec![0; w * h], of: vec![0; w * h], letters: Vec::new(), rows: rows.len() };
    // Everything's ink, to put its middle in the plane's.
    let mut pens = Vec::new();
    let (mut top, mut low) = (f32::MAX, f32::MIN);
    for (n, (text, size, foot, line)) in rows.iter().enumerate() {
        let mut x = -width(face, text, *size) * 0.5;
        let chars: Vec<char> = text.chars().collect();
        for (k, c) in chars.iter().enumerate() {
            let near = |a: &str| chars[k.saturating_sub(1)..].starts_with(&a.chars().collect::<Vec<_>>()) && k > 0 || chars[k..].starts_with(&a.chars().collect::<Vec<_>>());
            let mark = if near("<3") { 1 } else if near(":D") { 2 } else { 0 };
            if !c.is_whitespace() && *c != MAY_BREAK {
                let d = face.letter(*c, *size);
                if d.wide > 0 && d.high > 0 {
                    top = top.min(foot - d.top);
                    low = low.max(foot - d.top + d.high as f32);
                    pens.push((d, x, *foot, n, *line, mark));
                }
            }
            x += step(face, *c, *size);
        }
    }
    let up = (top + low) * 0.5;
    for (d, x, foot, row, line, mark) in pens {
        let (x0, y0) = ((x + d.left + w as f32 * 0.5).round() as i32, (foot - d.top - up + h as f32 * 0.5).round() as i32);
        let n = s.letters.len() as u16;
        let mut ink = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for gy in 0..d.high as i32 {
            for gx in 0..d.wide as i32 {
                let (px, py, c) = (x0 + gx, y0 + gy, d.covers[(gy as usize) * d.wide + gx as usize]);
                if c == 0 || px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                    continue;
                }
                let at = py as usize * w + px as usize;
                if c >= s.covers[at] {
                    s.of[at] = n;
                }
                s.covers[at] = s.covers[at].saturating_add(c);
                ink = [ink[0].min(px), ink[1].min(py), ink[2].max(px + 1), ink[3].max(py + 1)];
            }
        }
        let cm = |x: f32, y: f32| [x / DOTS - WIDE * 0.5, HIGH * 0.5 - y / DOTS];
        let (a, b) = (cm(ink[0] as f32, ink[3] as f32), cm(ink[2] as f32, ink[1] as f32));
        s.letters.push(Letter { mid: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], reach: [(b[0] - a[0]) * 0.5, (b[1] - a[1]) * 0.5], row, line, mark });
    }
    s
}

/// Squared distances to the nearest dot where `f` is 0, along one row or column (Felzenszwalb and Huttenlocher).
fn nearest(f: &mut [f32], v: &mut [usize], z: &mut [f32], out: &mut [f32]) {
    let n = f.len();
    let (mut k, inf) = (0usize, 1e12f32);
    v[0] = 0;
    z[0] = -inf;
    z[1] = inf;
    for q in 1..n {
        loop {
            let r = v[k];
            let s = ((f[q] + (q * q) as f32) - (f[r] + (r * r) as f32)) / (2.0 * (q - r) as f32);
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                v[0] = q;
                z[0] = -inf;
                z[1] = inf;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = inf;
            }
            break;
        }
    }
    k = 0;
    for (q, o) in out.iter_mut().enumerate().take(n) {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let d = q as f32 - v[k] as f32;
        *o = d * d + f[v[k]];
    }
    f.copy_from_slice(&out[..n]);
}
fn squared(field: &mut [f32], w: usize, h: usize) {
    let n = w.max(h);
    let (mut v, mut z, mut out) = (vec![0; n], vec![0.0; n + 1], vec![0.0; n]);
    let mut column = vec![0.0; h];
    for x in 0..w {
        for y in 0..h {
            column[y] = field[y * w + x];
        }
        nearest(&mut column, &mut v, &mut z, &mut out);
        for y in 0..h {
            field[y * w + x] = column[y];
        }
    }
    for row in field.chunks_exact_mut(w) {
        nearest(row, &mut v, &mut z, &mut out);
    }
}
/// Dots from the edge of what is covered, above 0 inside.
fn edge(covers: &[u8], w: usize, h: usize) -> Vec<f32> {
    let side = |inside: bool| {
        let mut f: Vec<f32> = covers
            .iter()
            .map(|c| {
                let a = f32::from(*c) / 255.0;
                let a = if inside { 1.0 - a } else { a };
                // (A dot that is covered in part has the edge in it.)
                if a >= 1.0 { 0.0 } else if a <= 0.0 { 1e9 } else { (0.5 - a).max(0.0).powi(2) }
            })
            .collect();
        squared(&mut f, w, h);
        f
    };
    let (out, inn) = (side(false), side(true));
    out.iter().zip(&inn).zip(covers).map(|((o, i), c)| if (1..255).contains(c) { f32::from(*c) / 255.0 - 0.5 } else { i.sqrt() - o.sqrt() - 0.5 * (i - o).signum() }).collect()
}

/// `covers` spread softly: every twelfth dot of each side, and smooth between them.
fn breath(s: &Sheet) -> impl Fn(usize, usize) -> f32 {
    const BY: usize = 12;
    let (w, h) = (s.w / BY, s.h / BY);
    let mut a = vec![0.0f32; w * h];
    for y in 0..h * BY {
        for x in 0..w * BY {
            a[y / BY * w + x / BY] += f32::from(s.covers[y * s.w + x]) / 255.0 / (BY * BY) as f32;
        }
    }
    // Three times an average over a square is as good as a bell.
    for _ in 0..3 {
        for along in [true, false] {
            let b = a.clone();
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    let sum: f32 = (-3..=3).map(|k| if along { (x + k, y) } else { (x, y + k) }).filter(|(x, y)| *x >= 0 && *y >= 0 && *x < w as i32 && *y < h as i32).map(|(x, y)| b[y as usize * w + x as usize]).sum();
                    a[y as usize * w + x as usize] = sum / 7.0;
                }
            }
        }
    }
    move |x, y| {
        let (u, v) = ((x as f32 + 0.5) / BY as f32 - 0.5, (y as f32 + 0.5) / BY as f32 - 0.5);
        let (i, j) = (u.floor(), v.floor());
        let at = |x: f32, y: f32| a[(y.max(0.0) as usize).min(h - 1) * w + (x.max(0.0) as usize).min(w - 1)];
        let (f, g) = (u - i, v - j);
        let m = (at(i, j) * (1.0 - f) + at(i + 1.0, j) * f) * (1.0 - g) + (at(i, j + 1.0) * (1.0 - f) + at(i + 1.0, j + 1.0) * f) * g;
        1.0 - (-m * 7.0).exp()
    }
}

/// `PLACES` places evenly in the letters, dots; and how far apart they are.
fn evenly(s: &Sheet) -> (Vec<[f32; 2]>, f32) {
    let at = |gap: f32| {
        let (mut out, rise) = (Vec::new(), gap * 0.866_025_4);
        for j in 0..(s.h as f32 / rise) as usize {
            for i in 0..(s.w as f32 / gap) as usize {
                let p = [(i as f32 + if j % 2 == 0 { 0.25 } else { 0.75 }) * gap, (j as f32 + 0.5) * rise];
                let k = (p[1] as usize).min(s.h - 1) * s.w + (p[0] as usize).min(s.w - 1);
                if s.covers[k] >= 110 {
                    out.push(p);
                }
            }
        }
        out
    };
    let (mut low, mut high) = (0.3f32, 12.0f32);
    for _ in 0..18 {
        let mid = (low + high) * 0.5;
        if at(mid).len() > PLACES { low = mid } else { high = mid }
    }
    let mut all = at(high);
    if all.is_empty() {
        all.push([s.w as f32 * 0.5, s.h as f32 * 0.5]);
    }
    // The few that are missing share a place with another.
    let n = all.len();
    for k in 0..PLACES - n {
        all.push(all[(k * 7919) % n]);
    }
    (all, high)
}

/// The share of a letter's light each place has: together they are even, whatever their neighbours.
fn shares(all: &[[f32; 2]], gap: f32, w: usize) -> Vec<f32> {
    let cell = gap * 2.6;
    let across = (w as f32 / cell) as usize + 2;
    let key = |p: &[f32; 2]| (p[1] / cell) as usize * across + (p[0] / cell) as usize;
    let most = all.iter().map(key).max().unwrap_or(0) + across + 2;
    let mut cells = vec![Vec::new(); most + 1];
    for (k, p) in all.iter().enumerate() {
        cells[key(p)].push(k as u32);
    }
    let even = gap * 0.7;
    all.iter()
        .map(|p| {
            let (cx, cy) = ((p[0] / cell) as i32, (p[1] / cell) as i32);
            let mut sum = 0.0;
            for y in (cy - 1).max(0)..=cy + 1 {
                for x in (cx - 1).max(0)..=cx + 1 {
                    for k in cells.get(y as usize * across + x as usize).into_iter().flatten() {
                        let q = all[*k as usize];
                        sum += (-((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)) / (2.0 * even * even)).exp();
                    }
                }
            }
            1.0 / sum
        })
        .collect()
}

fn degrees(cm: f32) -> f32 {
    (cm / 200.0).atan().to_degrees() * 2.0
}

impl Words {
    /// Draws a message, its word and its lines each in letters of their own: some tenths of a second, on any thread.
    pub fn new(for_word: &dyn Face, for_lines: &dyn Face, m: &Message) -> Self {
        let face = for_word;
        // The word: as large as fits in 64 by 15 centimetres.
        let probe = 200.0;
        let (mut top, mut low) = (0.0f32, 0.0f32);
        for c in m.word.chars() {
            let d = face.letter(c, probe);
            (top, low) = (top.max(d.top), low.min(d.top - d.high as f32));
        }
        let size = probe * (64.0 * DOTS / width(face, m.word, probe)).min(15.0 * DOTS / (top - low).max(1.0));
        let word = drawn(face, &[(m.word.to_string(), size, 0.0, 0)]);
        let face = for_lines;
        // The lines: the first one larger; a little room between them, less between the rows of one.
        let mut by = 1.0;
        let (lines, high_letter) = loop {
            let mut sizes = [5.8, 4.5, 4.5].map(|cm: f32| cm * DOTS * by);
            // (The first line stays one row where it is only a little too long for it.)
            let first = width(face, m.lines[0], sizes[0]) / (78.0 * DOTS);
            if (1.0..1.45).contains(&first) {
                sizes[0] /= first * 1.001;
            }
            let mut rows = Vec::new();
            let mut foot = 0.0;
            for (n, line) in m.lines.iter().enumerate() {
                for (k, row) in wrap(face, line, sizes[n], 78.0 * DOTS).into_iter().enumerate() {
                    foot += if n == 0 && k == 0 { 0.0 } else { sizes[n] * if k == 0 { 1.72 } else { 1.26 } };
                    rows.push((row, sizes[n], foot, n));
                }
            }
            // (An H, or a sign where there are only those.)
            let h = face.letter(m.lines[1].chars().find(|c| *c > '\u{2e80}').unwrap_or('H'), sizes[1]).high as f32 / DOTS;
            if foot / DOTS < 33.0 || by < 0.6 {
                break (drawn(face, &rows), h);
            }
            by *= 0.95;
        };
        let cap = for_word.letter(m.word.chars().next().unwrap_or('H'), size).high as f32 / DOTS;
        let sheets = [word, lines];
        let mut data = vec![[0.0f32; 4]; 8 + 2 * PLACES * 5 + 512];
        data[0][0] = PLACES as f32;
        let mut fit = [Fit::default(); 2];
        let (w, h) = (sheets[0].w, sheets[0].h);
        let mut picture = vec![0u8; w * h * 4];
        // The word said again in the first line: which of its letters begin it, and how much smaller they are.
        let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != MAY_BREAK).collect::<Vec<_>>();
        let (first, said) = (bare(m.lines[0]), bare(m.word));
        let again = first.windows(said.len().max(1)).position(|x| x == &said[..]);
        for (t, s) in sheets.iter().enumerate() {
            let edges = edge(&s.covers, w, h);
            let soft = breath(s);
            for y in 0..h {
                for x in 0..w {
                    let k = y * w + x;
                    picture[k * 4 + t] = ((edges[k] / DOTS / RANGE * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                    picture[k * 4 + 2 + t] = (soft(x, y) * 255.0).round() as u8;
                }
            }
            let (mut all, gap) = evenly(s);
            let letter = |p: &[f32; 2]| usize::from(s.of[(p[1] as usize).min(h - 1) * w + (p[0] as usize).min(w - 1)]);
            all.sort_by(|a, b| letter(a).cmp(&letter(b)).then(a[0].total_cmp(&b[0])).then(a[1].total_cmp(&b[1])));
            let share = shares(&all, gap, w);
            let cm: Vec<[f32; 2]> = all.iter().map(|p| [p[0] / DOTS - WIDE * 0.5, HIGH * 0.5 - p[1] / DOTS]).collect();
            let order = |of: &dyn Fn(&[f32; 2]) -> f32| {
                let mut o: Vec<usize> = (0..PLACES).collect();
                o.sort_by(|a, b| of(&cm[*a]).total_cmp(&of(&cm[*b])));
                o
            };
            let orders = [order(&|p| p[0]), order(&|p| p[1]), order(&|p| p[0].hypot(p[1]))];
            let base = 8 + t * PLACES * 5;
            let most = edges.iter().copied().fold(0.1, f32::max);
            for (k, p) in all.iter().enumerate() {
                let l = &s.letters[letter(p).min(s.letters.len() - 1)];
                let deep = edges[(p[1] as usize).min(h - 1) * w + (p[0] as usize).min(w - 1)].max(0.0) / most;
                let row = &mut data[base + k * 5..][..5];
                row[0] = [cm[k][0], cm[k][1], l.mid[0], l.mid[1]];
                row[1] = [l.reach[0], l.reach[1], deep, share[k]];
                row[2] = [letter(p) as f32, l.row as f32, l.line as f32, f32::from(l.mark)];
                row[3][0] = k as f32 / PLACES as f32;
                row[4] = [orders[0][k] as f32, orders[1][k] as f32, orders[2][k] as f32, 0.0];
            }
            for (n, o) in orders.iter().enumerate() {
                for (rank, k) in o.iter().enumerate() {
                    data[base + k * 5 + 3][n + 1] = rank as f32 / PLACES as f32;
                }
            }
            for (k, l) in s.letters.iter().enumerate().take(240) {
                data[8 + 2 * PLACES * 5 + t * 256 + k] = [l.mid[0], l.mid[1], l.reach[0], l.reach[1]];
            }
            // The rows, behind the letters.
            for r in 0..s.rows.min(16) {
                let of = || s.letters.iter().filter(|l| l.row == r);
                let (left, right) = (of().map(|l| l.mid[0] - l.reach[0]).fold(f32::MAX, f32::min), of().map(|l| l.mid[0] + l.reach[0]).fold(f32::MIN, f32::max));
                let (low, high) = (of().map(|l| l.mid[1] - l.reach[1]).fold(f32::MAX, f32::min), of().map(|l| l.mid[1] + l.reach[1]).fold(f32::MIN, f32::max));
                data[8 + 2 * PLACES * 5 + t * 256 + 240 + r] = [(low + high) * 0.5, left, right, of().next().map_or(0.0, |l| l.line as f32)];
            }
            let side = |f: &dyn Fn(&Letter) -> f32, most: bool| s.letters.iter().map(f).fold(if most { f32::MIN } else { f32::MAX }, if most { f32::max } else { f32::min });
            let (l, b, r, a) = (side(&|l| l.mid[0] - l.reach[0], false), side(&|l| l.mid[1] - l.reach[1], false), side(&|l| l.mid[0] + l.reach[0], true), side(&|l| l.mid[1] + l.reach[1], true));
            data[1 + t * 3] = [s.letters.len() as f32, s.rows as f32, gap / DOTS, 0.0];
            data[2 + t * 3] = [l, b, r, a];
            fit[t] = Fit { letter: degrees(if t == 0 { cap } else { high_letter }), wide: degrees(r - l), high: degrees(a - b), rows: s.rows };
        }
        // (A row that wraps in between splits nothing of it: letters are counted.)
        let again = again.filter(|k| k + said.len() <= sheets[1].letters.len());
        data[6] = [again.map_or(-1.0, |k| k as f32), again.map_or(0.3, |k| sheets[1].letters[k].reach[1] / sheets[0].letters[0].reach[1]), 0.0, 0.0];
        let mark = |m: u8| {
            let all: Vec<_> = sheets[1].letters.iter().filter(|l| l.mark == m).map(|l| l.mid).collect();
            [0, 1].map(|k| all.iter().map(|p| p[k]).sum::<f32>() / all.len().max(1) as f32)
        };
        let (a, b) = (mark(1), mark(2));
        data[7] = [a[0], a[1], b[0], b[1]];
        Self { data, picture, size: [w as u32, h as u32], fit }
    }
}
