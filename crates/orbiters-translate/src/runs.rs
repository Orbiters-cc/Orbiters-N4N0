//! A line as the detector finds it can run over more than text: on a station sign "← 西口 ← [toilets] 北口 ↑" was one
//! box (sandbox, 2026-11-13), its cover hid the pictogram and its translation was drawn as tall as the whole box. Here a
//! line is cut into the runs of letters it really holds, from where the recogniser read each letter and how sure it was:
//! arrows, symbols and what it was unsure of (a pictogram read as a stray letter) part runs and are left visible, and so
//! do gaps wider than a letter. Each run gets a box tight to its letters (their height, a little more), so that its
//! cover hides only text and its translation is never taller than the original letters.

use crate::ocr::{Line, TextBox};

/// A letter counts as text from this sureness.
const SURE_LETTER: f32 = 0.5;
/// Letters' middles further apart than this many letter heights part two runs (a Latin word space is about one, a Korean one two; a pictogram between two labels several).
const GAP: f32 = 3.0;
/// A run's box: its letters' height times this, and this much of a letter height before and after them.
pub const RUN_HEIGHT: f32 = 1.5;
const RUN_PAD: f32 = 0.45;
/// Past a run's measured strokes on either end, letter heights: what antialiasing and a glyph's soft edge reach.
const INK_SIDE: f32 = 0.15;
/// The widest a letter is held (the steps it stays the recogniser's best guess), in letter heights. A letter is about as
/// wide as it is high or less (W, a CJK square); batch 1207's near17g board had three slider bars, one above the other,
/// read as one "三" held over 2.5 letter heights, at 100% in both eyes.
pub(crate) const WIDEST_LETTER: f32 = 1.6;

/// The letters' own height in a box the detector made larger by its "unclip" distance on every side (DB's
/// `d = area × 1.5 / perimeter`, found back by halving: the larger the letters, the larger the box).
pub fn letter_height(b: &TextBox) -> f32 {
    let (big_w, big_h) = (b.length(), b.thickness());
    // The box made of letters `h` high (and as much shorter along as across).
    let grown = |h: f32| {
        let w = (big_w - big_h + h).max(h);
        h + 2.0 * 1.5 * w * h / (2.0 * (w + h)).max(1e-3)
    };
    let (mut lo, mut hi) = (0.0f32, big_h);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if grown(mid) > big_h {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    lo.max(1.0)
}

fn letters_in(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric)
}

/// Marks that belong inside a run of text (between its letters), but never start or end one on their own: a run takes those
/// right before its first letter or after its last as its own (a hashtag's "#", a handle's "@", "！", "〜"), so that its cover
/// hides the whole line and never leaves them standing beside it (batch 1209: "さくらい〜" covered without its "〜", and
/// "企画·運営" cut in two at its "·", U+00B7, which this list did not have).
fn joins(s: &str) -> bool {
    let t = s.trim();
    t.is_empty() || t.chars().all(|c| "、。，．・ー！？!?.,'’:;-&()「」『』（）【】/／·•‧∙⋅|｜〜～~＃#@＠_＿：＆".contains(c))
}

/// A point of the box at (along, across), both 0..1.
fn at(b: &TextBox, along: f32, across: f32) -> [f32; 2] {
    let [tl, tr, br, bl] = b.corners;
    let top = [tl[0] + (tr[0] - tl[0]) * along, tl[1] + (tr[1] - tl[1]) * along];
    let bottom = [bl[0] + (br[0] - bl[0]) * along, bl[1] + (br[1] - bl[1]) * along];
    [top[0] + (bottom[0] - top[0]) * across, top[1] + (bottom[1] - top[1]) * across]
}

/// The letters' own pixels in a detected box (batch 1209). DB's box is not its letters made larger by the unclip distance that
/// [`letter_height`] undoes: the detector's map is a shrunk kernel of the text, and the unclipped box is about the letters with a
/// margin that changes with the size and the picture's scale (on a board read at 0.58 x: letters 15 px high in boxes 21 to 29 px
/// thick, which `letter_height` made 9 to 12 px). With letters estimated a third too small, two letters on either side of a
/// "・" were "further apart than three letters" and the line was cut there, each run's cover was too thin and too short for
/// its strokes (their ends stood out above, below and beside it), and the translation was drawn a third too small. So the
/// letters are measured where they are: the band across the box their strokes fill, and the columns along it that have ink.
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    /// Across the box (0 its first side, 1 the other), where the letters' band starts and ends.
    pub across: [f32; 2],
    /// Along the box, for each of its equal steps (0..1), whether the band has ink there.
    pub cols: Vec<bool>,
    /// The band's height, picture pixels.
    pub height: f32,
}

impl Ink {
    /// The furthest ink reached from `from` (along, 0..1) going one way (`step` -1 or 1) without crossing a gap wider than
    /// `gap` (along) nor going past `limit`.
    fn reach(&self, from: f32, step: i32, gap: f32, limit: f32) -> Option<f32> {
        let n = self.cols.len();
        let col = |a: f32| ((a * n as f32).floor() as i64).clamp(0, n as i64 - 1);
        let (mut i, end) = (col(from), col(limit));
        let most_gap = (gap * n as f32).ceil() as i64;
        let (mut found, mut empty) = (None, 0i64);
        loop {
            if self.cols[i as usize] {
                found = Some(i);
                empty = 0;
            } else {
                empty += 1;
                if empty > most_gap {
                    break;
                }
            }
            if i == end {
                break;
            }
            i += step as i64;
        }
        found.map(|i| if step < 0 { i as f32 / n as f32 } else { (i + 1) as f32 / n as f32 })
    }
}

/// The box sampled on a grid (along x across) and which samples are ink: those far in colour from the commonest colour
/// (the surface; letters are thin, most of a padded box is what they are written on). `None` where nothing stands out.
fn ink_grid(picture: crate::ocr::Rgba, b: &TextBox) -> Option<(Vec<bool>, usize, usize)> {
    let (length, thickness) = (b.length(), b.thickness());
    if length < 2.0 || thickness < 2.0 {
        return None;
    }
    let nx = (length.ceil() as usize).clamp(16, 256);
    let ny = (thickness.ceil() as usize).clamp(8, 48);
    let mut samples = Vec::with_capacity(nx * ny);
    for j in 0..ny {
        for i in 0..nx {
            let p = at(b, (i as f32 + 0.5) / nx as f32, (j as f32 + 0.5) / ny as f32);
            samples.push(picture.sample(p[0], p[1]));
        }
    }
    // The surface: the commonest colour in the box (letters are thin; most of a padded box is what they are written on),
    // counted in bins of 24 levels a channel (11 a channel; an array, not a map: this runs on every box of every look).
    let bin = |p: &[f32; 3]| (p[0].clamp(0.0, 255.0) as usize / 24) * 121 + (p[1].clamp(0.0, 255.0) as usize / 24) * 11 + p[2].clamp(0.0, 255.0) as usize / 24;
    let mut counts = vec![(0u32, [0f32; 3]); 11 * 11 * 11];
    for p in &samples {
        let e = &mut counts[bin(p)];
        e.0 += 1;
        for k in 0..3 {
            e.1[k] += p[k];
        }
    }
    let (n, sum) = counts.iter().max_by_key(|(n, _)| *n).copied()?;
    if n == 0 {
        return None;
    }
    let bg = sum.map(|v| v / n as f32);
    let far: Vec<f32> = samples.iter().map(|p| ((p[0] - bg[0]).powi(2) + (p[1] - bg[1]).powi(2) + (p[2] - bg[2]).powi(2)).sqrt()).collect();
    let mut sorted = far.clone();
    let k = sorted.len() * 98 / 100;
    let strongest = *sorted.select_nth_unstable_by(k, f32::total_cmp).1;
    if strongest < 40.0 {
        return None;
    }
    Some((far.iter().map(|&d| d >= (0.45 * strongest).max(28.0)).collect(), nx, ny))
}

/// [`Ink`] of `b` in `picture` (the box in its pixels). `None` where the letters do not stand out from their surface.
pub fn measure(picture: crate::ocr::Rgba, b: &TextBox) -> Option<Ink> {
    let (ink, nx, ny) = ink_grid(picture, b)?;
    band(&ink, nx, ny, b.thickness())
}

/// The letters' band of a box's ink grid ([`ink_grid`]).
fn band(ink: &[bool], nx: usize, ny: usize, thickness: f32) -> Option<Ink> {
    let rows: Vec<usize> = (0..ny).map(|j| ink[j * nx..(j + 1) * nx].iter().filter(|&&v| v).count()).collect();
    // The band of rows round the fullest one of the box's middle, up to the first row with no ink either way.
    let peak = (ny / 5..(ny * 4 / 5).max(ny / 5 + 1)).max_by_key(|&j| rows[j])?;
    if rows[peak] == 0 {
        return None;
    }
    let (mut top, mut bottom) = (peak, peak + 1);
    while top > 0 && rows[top - 1] > 0 {
        top -= 1;
    }
    while bottom < ny && rows[bottom] > 0 {
        bottom += 1;
    }
    let across = [top as f32 / ny as f32, bottom as f32 / ny as f32];
    let height = (across[1] - across[0]) * thickness;
    if height < 0.2 * thickness {
        return None;
    }
    let cols = (0..nx).map(|i| (top..bottom).any(|j| ink[j * nx + i])).collect();
    Some(Ink { across, cols, height })
}

/// Batch 1209 (Enzo's board at an angle: "エンジン・カズミ" and the handle under it, 7 px apart, came out of the detector as
/// one box, read as nonsense and covered both): the lines of a box, one box each. A box whose letters lie in two or more
/// bands one above the other, parted by rows with no ink no wider than the bands are high, is cut between them; any other
/// box is itself. A single letter's strokes ("二", "三": thin bands far apart) are not lines.
pub fn lines_in(picture: crate::ocr::Rgba, b: &TextBox) -> Vec<TextBox> {
    lines_measured(picture, b).into_iter().map(|(b, _)| b).collect()
}

/// [`lines_in`], each box with its letters measured ([`measure`]) where that was done on the way (`Some`; a box left
/// whole), so that a look measures a box's strokes once.
pub fn lines_measured(picture: crate::ocr::Rgba, b: &TextBox) -> Vec<(TextBox, Option<Option<Ink>>)> {
    if b.vertical || b.thickness() < 12.0 || b.length() < 1.5 * b.thickness() {
        return vec![(b.clone(), None)];
    }
    let Some((ink, nx, ny)) = ink_grid(picture, b) else { return vec![(b.clone(), Some(None))] };
    let whole = || vec![(b.clone(), Some(band(&ink, nx, ny, b.thickness())))];
    let rows: Vec<usize> = (0..ny).map(|j| ink[j * nx..(j + 1) * nx].iter().filter(|&&v| v).count()).collect();
    let fullest = rows.iter().copied().max().unwrap_or(0);
    let inked = |j: usize| rows[j] > (nx / 50).max(fullest / 12).max(1);
    // Bands of inked rows: [first, end) with their ink.
    let mut bands: Vec<(usize, usize, usize)> = Vec::new();
    let mut j = 0;
    while j < ny {
        if inked(j) {
            let start = j;
            while j < ny && inked(j) {
                j += 1;
            }
            bands.push((start, j, rows[start..j].iter().sum()));
        } else {
            j += 1;
        }
    }
    // Specks and rules (an underline, a dot) are no line: a band holds a fair share of the fullest band's ink and is
    // tall enough to be letters.
    let most = bands.iter().map(|b| b.2).max().unwrap_or(0);
    let tallest = bands.iter().map(|b| b.1 - b.0).max().unwrap_or(0);
    bands.retain(|&(s, e, n)| 5 * n >= most && 2 * (e - s) >= tallest && e - s >= 3);
    if bands.len() < 2 {
        return whole();
    }
    // Lines are written closer than they are tall; strokes of one letter are not.
    if bands.windows(2).any(|w| {
        let gap = w[1].0 - w[0].1;
        let shorter = (w[0].1 - w[0].0).min(w[1].1 - w[1].0);
        gap < 2 || 2 * gap > 3 * shorter
    }) {
        return whole();
    }
    let k = bands.len();
    (0..k)
        .map(|i| {
            let (s, e, _) = bands[i];
            let pad = 0.3 * (e - s) as f32;
            // Half way to the next band at most.
            let lo = if i == 0 { 0.0 } else { (s as f32 - pad).max((bands[i - 1].1 + s) as f32 / 2.0) };
            let hi = if i + 1 == k { ny as f32 } else { (e as f32 + pad).min((e + bands[i + 1].0) as f32 / 2.0) };
            let (lo, hi) = (lo / ny as f32, hi / ny as f32);
            (TextBox { corners: [at(b, 0.0, lo), at(b, 1.0, lo), at(b, 1.0, hi), at(b, 0.0, hi)], score: b.score, vertical: false }, None)
        })
        .collect()
}

/// The runs of text of a line, each a line of its own with a box tight to its letters. A line read without letter
/// places (another reader's) is kept whole.
pub fn split(line: &Line) -> Vec<Line> {
    split_with(line, None)
}

/// [`split`] with the letters measured in the picture the line was read in ([`measure`]): their height parts runs and sizes
/// each run's box, which reaches the ends of their strokes.
pub fn split_seen(line: &Line, picture: crate::ocr::Rgba) -> Vec<Line> {
    split_with(line, measure(picture, &line.boxed).as_ref())
}

/// [`split_seen`] with its box's letters measured already ([`lines_measured`]).
pub fn split_measured(line: &Line, ink: Option<&Ink>) -> Vec<Line> {
    split_with(line, ink)
}

fn split_with(line: &Line, ink: Option<&Ink>) -> Vec<Line> {
    if line.glyphs.is_empty() {
        return vec![line.clone()];
    }
    let (length, thickness) = (line.boxed.length().max(1.0), line.boxed.thickness().max(1.0));
    let h = ink.map_or_else(|| letter_height(&line.boxed), |k| k.height).max(1.0);
    // CTC places a letter as a narrow peak, not over its width: gaps are measured between letters' middles. Letters of
    // one word or one CJK label are about a letter height apart or less; a pictogram or a panel's edge is several.
    let gap = GAP * h / length;
    let middle = |i: usize| (line.glyphs[i].1[0] + line.glyphs[i].1[1]) / 2.0;
    // A letter held far wider than letters are is a shape the recogniser named (bars, a rule, a frame's edge): like an
    // unsure letter it parts runs and never ends one, so alone it is no text.
    let letter = |i: usize| letters_in(&line.glyphs[i].0) && (line.glyphs[i].1[1] - line.glyphs[i].1[0]) * length <= WIDEST_LETTER * h;
    // Runs of glyph indices.
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut last_letter: Option<usize> = None;
    for (i, (text, _, _)) in line.glyphs.iter().enumerate() {
        // Any letter, sure or not: a misread letter inside a word ("West Fxit") does not part it. Unsure letters are only
        // left out at a run's ends (below).
        if letter(i) {
            if let Some(j) = last_letter {
                if middle(i) - middle(j) > gap {
                    runs.push(std::mem::take(&mut current));
                }
            }
            current.push(i);
            last_letter = Some(i);
        } else if joins(text) {
            current.push(i);
        } else {
            // An arrow, a symbol, a letter read without sureness: the run ends before it.
            runs.push(std::mem::take(&mut current));
            last_letter = None;
        }
    }
    runs.push(current);
    let half = (RUN_HEIGHT * h / 2.0 / thickness).min(0.5);
    let pad = RUN_PAD * h / length;
    // Across: the letters' measured band and a quarter of a letter more on each side (a run's box is RUN_HEIGHT letters).
    let (c0, c1) = match ink {
        Some(k) => {
            let margin = 0.5 * (RUN_HEIGHT - 1.0) * h / thickness;
            (k.across[0] - margin, k.across[1] + margin)
        }
        None => (0.5 - half, 0.5 + half),
    };
    let visible = |i: usize| !line.glyphs[i].0.trim().is_empty();
    runs.into_iter()
        .filter_map(|run| {
            // Marks, and letters read without sureness (a pictogram's edge read as one), at its ends are not part of it.
            let kept = |i: &&usize| letter(**i) && line.glyphs[**i].2 >= SURE_LETTER;
            let mut first = *run.iter().find(kept)?;
            let mut last = *run.iter().rev().find(kept)?;
            // Letters of the run itself read without sureness at its ends: one may be an icon beside the words (a board's
            // title after its people pictogram); more, or a third of its letters, is the line read wrong there (batch 1209: a
            // small line at an angle read "作溢行" for "ワールド設計・制作進行", and its cover hid a third of it). Better no
            // translation than a part of the line covered with a part of its meaning.
            let unsure = run.iter().filter(|&&i| (i < first || i > last) && letter(i)).count();
            let letters = run.iter().filter(|&&i| letter(i)).count();
            if unsure >= 2 || 3 * unsure >= letters.max(1) && unsure > 0 && letters <= 3 {
                return None;
            }
            // The marks right before its first letter and after its last are its own ("#" of a hashtag, "！", "〜").
            while let Some(&i) = run.iter().rev().find(|&&i| i < first && visible(i)) {
                if letter(i) || !joins(&line.glyphs[i].0) || middle(first) - middle(i) > gap || line.glyphs[i].2 < SURE_LETTER {
                    break;
                }
                first = i;
            }
            while let Some(&i) = run.iter().find(|&&i| i > last && visible(i)) {
                if letter(i) || !joins(&line.glyphs[i].0) || middle(i) - middle(last) > gap || line.glyphs[i].2 < SURE_LETTER {
                    break;
                }
                last = i;
            }
            let text: String = line.glyphs[first..=last].iter().map(|g| g.0.as_str()).collect::<String>().trim().to_string();
            let sure: Vec<f32> = line.glyphs[first..=last].iter().filter(|g| letters_in(&g.0)).map(|g| g.2).collect();
            let (mut a0, mut a1) = ((line.glyphs[first].1[0] - pad).max(0.0), (line.glyphs[last].1[1] + pad).min(1.0));
            if let Some(k) = ink {
                // To the ends of the strokes, never past halfway to what the line holds before or after the run.
                let before = (0..first).rev().find(|&i| visible(i)).map_or(0.0, |i| 0.5 * (line.glyphs[i].1[1] + line.glyphs[first].1[0]));
                let after = (last + 1..line.glyphs.len()).find(|&i| visible(i)).map_or(1.0, |i| 0.5 * (line.glyphs[last].1[1] + line.glyphs[i].1[0]));
                let (reach, side) = (0.6 * h / length, INK_SIDE * h / length);
                if let Some(x) = k.reach(line.glyphs[first].1[0], -1, reach, before) {
                    a0 = (x.min(line.glyphs[first].1[0]) - side).max(before).max(0.0);
                }
                if let Some(x) = k.reach(line.glyphs[last].1[1], 1, reach, after) {
                    a1 = (x.max(line.glyphs[last].1[1]) + side).min(after).min(1.0);
                }
            }
            let corners = [at(&line.boxed, a0, c0), at(&line.boxed, a1, c0), at(&line.boxed, a1, c1), at(&line.boxed, a0, c1)];
            let glyphs = line.glyphs[first..=last].iter().map(|(t, s, p)| (t.clone(), [((s[0] - a0) / (a1 - a0).max(1e-4)).clamp(0.0, 1.0), ((s[1] - a0) / (a1 - a0).max(1e-4)).clamp(0.0, 1.0)], *p)).collect();
            Some(Line {
                boxed: TextBox { corners, score: line.boxed.score, vertical: line.boxed.vertical },
                text,
                confidence: sure.iter().sum::<f32>() / sure.len().max(1) as f32,
                reader: line.reader,
                glyphs,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::Reader;

    fn line(glyphs: &[(&str, f32, f32, f32)]) -> Line {
        // A box 1000 x 100 px (unclipped), horizontal.
        let boxed = TextBox { corners: [[0.0, 0.0], [1000.0, 0.0], [1000.0, 100.0], [0.0, 100.0]], score: 0.9, vertical: false };
        Line { boxed, text: glyphs.iter().map(|g| g.0).collect(), confidence: 0.9, reader: Reader::Main, glyphs: glyphs.iter().map(|g| (g.0.to_string(), [g.1, g.2], g.3)).collect() }
    }

    #[test]
    fn the_letters_height_is_found_inside_the_unclipped_box() {
        // Letters 40 px high on a 900 px line: d = 1.5 * 900 * 40 / (2 * 940) = 28.7, so 957 x 97 unclipped.
        let b = TextBox { corners: [[0.0, 0.0], [957.4, 0.0], [957.4, 97.4], [0.0, 97.4]], score: 1.0, vertical: false };
        assert!((letter_height(&b) - 40.0).abs() < 1.0, "{}", letter_height(&b));
    }

    #[test]
    fn arrows_and_pictograms_part_a_line_into_its_runs_of_text() {
        // "← 西口 ← [pictogram read as an unsure 'S'] 北口 ↑", as on the station's sign.
        let l = line(&[("←", 0.02, 0.06, 0.9), ("西", 0.10, 0.14, 0.99), ("口", 0.14, 0.18, 0.99), ("←", 0.30, 0.34, 0.8), ("S", 0.42, 0.45, 0.31), ("北", 0.62, 0.66, 0.98), ("口", 0.66, 0.70, 0.99), ("↑", 0.85, 0.9, 0.7)]);
        let runs = split(&l);
        assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["西口", "北口"]);
        // The first run's box ends before the arrow after it, and nothing covers the pictogram.
        let b = runs[0].boxed.bounds();
        assert!(b[0] > 60.0 && b[2] < 300.0, "{b:?}");
        assert!(!runs.iter().any(|r| r.boxed.bounds()[0] < 450.0 && r.boxed.bounds()[2] > 420.0), "the pictogram stays visible");
        // As tall as the letters, a little more: never the whole box.
        let h = letter_height(&l.boxed);
        assert!((runs[0].boxed.thickness() - RUN_HEIGHT * h).abs() < 1.0 && runs[0].boxed.thickness() < l.boxed.thickness());
    }

    #[test]
    fn words_stay_together_and_far_ones_part() {
        let l = line(&[("W", 0.10, 0.12, 0.99), ("e", 0.12, 0.14, 0.99), (" ", 0.14, 0.16, 0.9), ("s", 0.16, 0.18, 0.99), ("t", 0.18, 0.2, 0.99), ("E", 0.70, 0.72, 0.99), ("x", 0.72, 0.74, 0.99)]);
        let runs = split(&l);
        assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["We st", "Ex"]);
        assert_eq!(split(&Line { glyphs: vec![], ..l.clone() }).len(), 1, "a line without letter places is kept whole");
    }

    /// near17g: three slider bars, one above the other, read as one "三" held along most of their length (2.5 letter
    /// heights) and shown as "3". A letter that wide is a shape; the same glyph a letter wide is text, and a word beside
    /// the shape stays.
    #[test]
    fn a_letter_held_far_wider_than_letters_are_is_no_text() {
        let h = letter_height(&line(&[]).boxed);
        let wide = WIDEST_LETTER * h / 1000.0;
        let bars = line(&[("三", 0.10, 0.10 + 2.5 * h / 1000.0, 0.99)]);
        assert!(split(&bars).is_empty(), "{:?}", split(&bars).iter().map(|r| &r.text).collect::<Vec<_>>());
        let letter = line(&[("三", 0.45, 0.45 + 0.9 * h / 1000.0, 0.99)]);
        assert_eq!(split(&letter).iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["三"]);
        let beside = line(&[("三", 0.05, 0.05 + 2.0 * wide, 0.99), ("E", 0.60, 0.62, 0.99), ("x", 0.62, 0.64, 0.99)]);
        assert_eq!(split(&beside).iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["Ex"]);
    }

    /// A board's line drawn light on dark, and a box round it as PP-OCR's detector makes it at about 0.6 x (batch 1209: letters
    /// 15 px high in a box 25 px thick, a few pixels of margin at either end), with each letter read where it is drawn.
    fn drawn(text: &str, size: f32) -> (crate::picture::Picture, Line, [f32; 4]) {
        let pic = crate::picture::draw_text(40 + (size * text.chars().count() as f32 * 1.1) as u32, (size * 3.0) as u32, [72, 60, 49], &[crate::picture::Text { text: text.into(), at: [20.0, size], size, colour: [242, 236, 226] }]);
        // The strokes' bounds.
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..pic.height {
            for x in 0..pic.width {
                if pic.pixel(x, y)[0] > 150 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                }
            }
        }
        let (bx0, bx1, by0, by1) = (x0 as f32 - 4.0, x1 as f32 + 4.0, y0 as f32 - 5.0, y1 as f32 + 5.0);
        let boxed = TextBox { corners: [[bx0, by0], [bx1, by0], [bx1, by1], [bx0, by1]], score: 0.9, vertical: false };
        let n = text.chars().count() as f32;
        // CTC's narrow peaks, about each letter's middle.
        let glyphs = text.chars().enumerate().map(|(i, c)| {
            let middle = (x0 as f32 + (i as f32 + 0.5) / n * (x1 - x0) as f32 - bx0) / (bx1 - bx0);
            (c.to_string(), [middle - 0.01, middle + 0.01], 0.99)
        }).collect();
        (pic, Line { boxed, text: text.into(), confidence: 0.99, reader: Reader::Main, glyphs }, [x0 as f32, y0 as f32, x1 as f32, y1 as f32])
    }

    /// Batch 1209, Enzo's board at an angle: a name and the handle under it, a few pixels apart, came out of the detector as
    /// one box; it is cut into one box a line, each holding its own line's strokes. A line alone, and a line of letters made
    /// of bars ("二三"), stay one box.
    #[test]
    fn a_box_over_two_lines_is_cut_into_its_lines() {
        let bounds = |pic: &crate::picture::Picture, rows: std::ops::Range<u32>| {
            let (mut y0, mut y1) = (u32::MAX, 0);
            for y in rows {
                for x in 0..pic.width {
                    if pic.pixel(x, y)[0] > 150 {
                        (y0, y1) = (y0.min(y), y1.max(y + 1));
                    }
                }
            }
            [y0 as f32, y1 as f32]
        };
        let background = [72, 60, 49];
        let text = |t: &str, y: f32, size: f32| crate::picture::Text { text: t.into(), at: [20.0, y], size, colour: [242, 236, 226] };
        // Two lines, 11 px letters, 7 px apart (as on the board), in one box with the detector's margin.
        let pic = crate::picture::draw_text(240, 80, background, &[text("エンジン・カズミ", 20.0, 13.0), text("X @Engine_Kazumi", 38.0, 13.0)]);
        let ([a0, a1], [b0, b1]) = (bounds(&pic, 0..34), bounds(&pic, 34..80));
        assert!(a1 < b0, "two lines apart: {a0}..{a1} and {b0}..{b1}");
        let boxed = TextBox { corners: [[14.0, a0 - 5.0], [200.0, a0 - 5.0], [200.0, b1 + 5.0], [14.0, b1 + 5.0]], score: 0.8, vertical: false };
        let lines = lines_in(pic.view(), &boxed);
        assert_eq!(lines.len(), 2, "{lines:?}");
        let (first, second) = (lines[0].bounds(), lines[1].bounds());
        assert!(first[1] <= a0 && first[3] >= a1 && first[3] < b0, "the first line's box {first:?} holds {a0}..{a1} and none of {b0}..{b1}");
        assert!(second[1] > a1 && second[1] <= b0 && second[3] >= b1, "the second line's box {second:?} holds {b0}..{b1}");
        for (t, size) in [("スタッフクレジット", 30.0), ("二三二三", 30.0)] {
            let (pic, line, _) = drawn(t, size);
            assert_eq!(lines_in(pic.view(), &line.boxed), vec![line.boxed.clone()], "{t}: one line");
        }
    }

    /// Batch 1209, Enzo's staff-credits board: "カフェ部屋・チル部屋モデル" and "企画·運営" were cut at their dots and translated
    /// as two pieces, and every cover was too thin and too short for the strokes it was to hide.
    #[test]
    fn a_line_measured_in_its_picture_is_one_run_whose_cover_reaches_its_strokes() {
        for (text, size) in [("カフェ部屋・チル部屋モデル", 14.0), ("企画·運営", 12.0), ("ご要望・ご感想をお待ちしてます！", 17.0), ("スタッフクレジット", 40.0)] {
            let (pic, line, ink) = drawn(text, size);
            let runs = split_seen(&line, pic.view());
            assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec![text], "{text} is one run");
            let b = runs[0].boxed.bounds();
            assert!(b[0] <= ink[0] && b[2] >= ink[2], "{text}: the cover {b:?} reaches both ends of the strokes {ink:?}");
            assert!(b[1] <= ink[1] && b[3] >= ink[3], "{text}: the cover {b:?} is as tall as the strokes {ink:?}");
            // And not much more than the letters: a quarter of a letter above and below, a little at the ends.
            let h = ink[3] - ink[1];
            assert!(b[3] - b[1] <= 1.7 * h && b[2] - b[0] <= ink[2] - ink[0] + 1.0 * h, "{text}: {b:?} round {ink:?}");
            let measured = measure(pic.view(), &line.boxed).unwrap();
            assert!((measured.height - h).abs() <= 0.15 * h + 1.0, "{text}: letters {} px high measured, {h} drawn", measured.height);
        }
    }

    /// Unsure letters at a run's end: one (an icon beside a title) leaves the run; two are the line misread, and no part of it is
    /// covered.
    #[test]
    fn a_run_misread_at_its_end_is_left_alone() {
        let icon = line(&[("S", 0.02, 0.04, 0.3), ("ス", 0.10, 0.12, 0.99), ("タ", 0.16, 0.18, 0.99), ("ッ", 0.22, 0.24, 0.99), ("フ", 0.28, 0.30, 0.99)]);
        assert_eq!(split(&icon).iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["スタッフ"]);
        let misread = line(&[("U", 0.10, 0.12, 0.4), ("夹", 0.16, 0.18, 0.3), ("ワ", 0.22, 0.24, 0.99), ("ー", 0.28, 0.30, 0.99), ("ル", 0.34, 0.36, 0.99), ("ド", 0.40, 0.42, 0.99)]);
        assert!(split(&misread).is_empty(), "{:?}", split(&misread).iter().map(|r| &r.text).collect::<Vec<_>>());
    }
}
