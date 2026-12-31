//! A page of widgets a person puts together (batch 1314), as the website's home page is one: the overlay's All tools. A widget has one of the sizes it looks good in, in
//! cells; where each stands follows from their order alone, each at the first place it fits, so nothing overlaps, nothing falls off, and what comes later never moves what is
//! before it. What is kept is that order, by names.

use serde::{Deserialize, Serialize};

/// Cells across and down.
pub type Cells = (u8, u8);

/// Lower than a cell: three of them stand over each other where two cells do, and three side by side where five do.
pub const SLIM: Cells = (2, 0);

/// A cell is so many steps across and down: what stands where is counted in steps, so that a low one fits among the others.
const STEPS: usize = 3;

fn steps(size: Cells) -> (usize, usize) {
    if size == SLIM { (5, 2) } else { (size.0.max(1) as usize * STEPS, size.1.max(1) as usize * STEPS) }
}

/// How large that is, in cells.
pub fn cells(size: Cells) -> (f32, f32) {
    let (w, h) = steps(size);
    (w as f32 / STEPS as f32, h as f32 / STEPS as f32)
}

/// A kind of widget a page can have.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    pub id: &'static str,
    /// The sizes it looks good in, the smallest first.
    pub sizes: &'static [Cells],
    /// The one it comes in.
    pub size: Cells,
    /// It can be there more than once, each of something else (a friend, a world).
    pub several: bool,
}

/// A widget on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Widget {
    pub kind: &'static str,
    /// Whose or which it is, for one there can be several of.
    pub of: String,
    /// What that is called: said where it is not known just now.
    pub name: String,
    pub size: Cells,
}

/// The same as it is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptWidget {
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub of: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub size: String,
}

/// A page as it is kept. Empty: nobody changed it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptPage {
    pub widgets: Vec<KeptWidget>,
    /// The kinds there were as it was kept: one a later version brings comes by itself, one taken away does not come back.
    pub known: Vec<String>,
}

impl KeptPage {
    /// Nobody changed the page: it is as it comes.
    pub fn is_usual(&self) -> bool {
        self.widgets.is_empty() && self.known.is_empty()
    }
}

fn said(size: Cells) -> String {
    format!("{}x{}", size.0, size.1)
}

fn read(size: &str) -> Option<Cells> {
    let (w, h) = size.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn kind<'a>(kinds: &'a [Kind], id: &str) -> Option<&'a Kind> {
    kinds.iter().find(|k| k.id == id)
}

impl Widget {
    pub fn new(kind: &Kind, of: &str) -> Self {
        Self { kind: kind.id, of: if kind.several { of.to_string() } else { String::new() }, name: String::new(), size: kind.size }
    }

    pub fn named(self, name: &str) -> Self {
        Self { name: name.to_string(), ..self }
    }

    /// The same widget, whatever its size.
    pub fn same(&self, other: &Widget) -> bool {
        self.kind == other.kind && self.of == other.of
    }
}

/// The page somebody kept, or `usual`. What this version does not know is passed over, a size a widget no longer has is the one it comes in, and a kind that was not there
/// yet and is on the usual page comes at its end.
pub fn page(kinds: &[Kind], usual: &[Widget], kept: &KeptPage) -> Vec<Widget> {
    if kept.is_usual() {
        return usual.to_vec();
    }
    let mut out: Vec<Widget> = Vec::with_capacity(kept.widgets.len());
    for k in &kept.widgets {
        let Some(kind) = kind(kinds, &k.kind) else { continue };
        let mut widget = Widget::new(kind, &k.of).named(&k.name);
        if let Some(size) = read(&k.size).filter(|s| kind.sizes.contains(s)) {
            widget.size = size;
        }
        if !(kind.several && widget.of.is_empty()) && !out.iter().any(|o| o.same(&widget)) {
            out.push(widget);
        }
    }
    out.extend(usual.iter().filter(|w| kept.known.iter().all(|k| k != w.kind) && kept.widgets.iter().all(|k| k.kind != w.kind)).cloned());
    out
}

/// What is kept of a page: nothing when it is the usual one.
pub fn keep(kinds: &[Kind], usual: &[Widget], page: &[Widget]) -> KeptPage {
    if page == usual {
        return KeptPage::default();
    }
    KeptPage {
        widgets: page.iter().map(|w| KeptWidget { kind: w.kind.into(), of: w.of.clone(), name: w.name.clone(), size: said(w.size) }).collect(),
        known: kinds.iter().map(|k| k.id.into()).collect(),
    }
}

/// Where a widget stands: its corner and its size, in steps ([`Place::cells`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Place {
    /// The same in cells: its corner, and its size.
    pub fn cells(&self) -> [f32; 4] {
        [self.x, self.y, self.w, self.h].map(|n| n as f32 / STEPS as f32)
    }
}

/// Where each of these goes on a page of `cols` columns of cells, in their order: the first place it fits, from the top and the left.
pub fn pack(sizes: &[Cells], cols: usize) -> Vec<Place> {
    let cols = cols.max(1) * STEPS;
    let mut taken: Vec<bool> = Vec::new();
    sizes.iter().map(|&size| {
        let (w, h) = steps(size);
        let w = w.min(cols);
        let free = |taken: &[bool], x: usize, y: usize| (y..y + h).all(|row| (x..x + w).all(|col| !taken.get(row * cols + col).copied().unwrap_or(false)));
        let at = (0..).find(|at| at % cols + w <= cols && free(&taken, at % cols, at / cols)).unwrap_or(0);
        let (x, y) = (at % cols, at / cols);
        if taken.len() < (y + h) * cols {
            taken.resize((y + h) * cols, false);
        }
        for row in y..y + h {
            taken[row * cols + x..row * cols + x + w].fill(true);
        }
        Place { x, y, w, h }
    }).collect()
}

/// How many rows of cells they take.
pub fn rows(places: &[Place]) -> usize {
    places.iter().map(|p| p.y + p.h).max().unwrap_or(0).div_ceil(STEPS)
}

/// The page with the widget at `from` moved to be the `to`th, or one that is not on it yet put there.
pub fn moved(page: &[Widget], widget: &Widget, to: usize) -> Vec<Widget> {
    let mut out: Vec<Widget> = page.iter().filter(|w| !w.same(widget)).cloned().collect();
    out.insert(to.min(out.len()), widget.clone());
    out
}

/// `shown` as it is now, with those of `before` that cannot be shown here just now (a tool of a headset on the desktop) back where they were: each after the one it followed.
pub fn with_absent(before: &[Widget], shown: &[Widget], absent: impl Fn(&Widget) -> bool) -> Vec<Widget> {
    let mut out = shown.to_vec();
    for (i, w) in before.iter().enumerate().filter(|(_, w)| absent(w)) {
        let after = before[..i].iter().rev().find_map(|b| out.iter().position(|o| o.same(b)));
        out.insert(after.map_or(0, |at| at + 1), w.clone());
    }
    out
}

/// Which of all the places `widget` could have is nearest to `at` (in cells, the middle of what is carried), as the order to put it in, and how far that is.
pub fn nearest(page: &[Widget], widget: &Widget, cols: usize, at: (f32, f32)) -> (usize, f32) {
    let others: Vec<Cells> = page.iter().filter(|w| !w.same(widget)).map(|w| w.size).collect();
    let mut best = (others.len(), f32::MAX);
    for to in 0..=others.len() {
        // (Only what is before it settles where it goes.)
        let mut sizes = others[..to].to_vec();
        sizes.push(widget.size);
        let Some(p) = pack(&sizes, cols).pop() else { continue };
        let [x, y, w, h] = p.cells();
        let far = (x + w / 2.0 - at.0).hypot(y + h / 2.0 - at.1);
        if far < best.1 - 1e-4 {
            best = (to, far);
        }
    }
    best
}

/// The size of a kind nearest to one pulled `(w, h)` cells large.
pub fn nearest_size(kind: &Kind, w: f32, h: f32) -> Cells {
    let far = |s: &Cells| (cells(*s).0 - w).powi(2) + (cells(*s).1 - h).powi(2);
    kind.sizes.iter().copied().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(kind.size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 5] = [
        Kind { id: "friends", sizes: &[(1, 1), (2, 1), (2, 2), (3, 3)], size: (2, 2), several: false },
        Kind { id: "playing", sizes: &[(1, 1), (2, 1), (5, 2)], size: (5, 2), several: false },
        Kind { id: "light", sizes: &[(1, 1), SLIM, (2, 1)], size: SLIM, several: false },
        Kind { id: "friend", sizes: &[(1, 1), (2, 1)], size: (2, 1), several: true },
        Kind { id: "wide", sizes: &[(8, 2)], size: (8, 2), several: false },
    ];

    fn usual() -> Vec<Widget> {
        ["friends", "playing", "light"].iter().map(|k| Widget::new(kind(&KINDS, k).unwrap(), "")).collect()
    }

    fn random(seed: u64) -> impl FnMut(usize) -> usize {
        let mut seed = seed;
        move |n| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        }
    }

    #[test]
    fn a_page_is_kept_and_read_back_and_nothing_is_kept_of_the_usual_one() {
        assert!(keep(&KINDS, &usual(), &usual()).is_usual());
        assert_eq!(page(&KINDS, &usual(), &KeptPage::default()), usual());
        let friend = |of: &str| Widget::new(&KINDS[3], of);
        let mut mine = moved(&usual(), &friend("one"), 0);
        mine.push(friend("two"));
        mine[1].size = (3, 3);
        let text = serde_json::to_string(&keep(&KINDS, &usual(), &mine)).unwrap();
        assert_eq!(page(&KINDS, &usual(), &serde_json::from_str(&text).unwrap()), mine, "{text}");
        // A page with everything taken away stays so.
        assert_eq!(page(&KINDS, &usual(), &keep(&KINDS, &usual(), &[])), []);
    }

    #[test]
    fn what_comes_and_goes_with_versions_does_no_harm() {
        let k = |kind: &str, of: &str, size: &str| KeptWidget { kind: kind.into(), of: of.into(), name: String::new(), size: size.into() };
        let kept = KeptPage {
            widgets: vec![k("gone", "", "2x2"), k("friends", "", "9x9"), k("friends", "", "1x1"), k("friend", "", "2x1"), k("friend", "a", "x"), k("friend", "a", "1x1")],
            known: vec!["gone".into(), "friends".into(), "friend".into(), "light".into()],
        };
        let got = page(&KINDS, &usual(), &kept);
        // "light" was there and was taken away; "playing" was not there yet.
        assert_eq!(got.iter().map(|w| (w.kind, w.of.as_str(), w.size)).collect::<Vec<_>>(), [("friends", "", (2, 2)), ("friend", "a", (2, 1)), ("playing", "", (5, 2))]);
    }

    #[test]
    fn nothing_overlaps_or_falls_off_and_what_comes_later_moves_nothing_before_it() {
        let mut next = random(3);
        for round in 0..4000 {
            let cols = [8, 4, 1][round % 3];
            let sizes: Vec<Cells> = (0..1 + next(24)).map(|_| if next(3) == 0 { SLIM } else { (1 + next(8) as u8, 1 + next(4) as u8) }).collect();
            let places = pack(&sizes, cols);
            for (i, p) in places.iter().enumerate() {
                assert!(p.x + p.w <= cols * STEPS && (p.w, p.h) == (steps(sizes[i]).0.min(cols * STEPS), steps(sizes[i]).1), "{sizes:?}");
                assert!(places[..i].iter().all(|q| p.x + p.w <= q.x || q.x + q.w <= p.x || p.y + p.h <= q.y || q.y + q.h <= p.y), "{sizes:?} {places:?}");
            }
            let some = next(sizes.len() + 1);
            assert_eq!(pack(&sizes[..some], cols), places[..some]);
        }
    }

    /// Wherever a widget stands, carried over that very place it is put there again.
    #[test]
    fn a_widget_held_over_its_place_keeps_it() {
        let mut next = random(9);
        for _ in 0..600 {
            let mut page: Vec<Widget> = (0..2 + next(12)).map(|i| Widget { size: KINDS[3].sizes[next(2)], ..Widget::new(&KINDS[3], &i.to_string()) }).collect();
            page.insert(next(page.len()), Widget { size: KINDS[0].sizes[next(4)], ..Widget::new(&KINDS[0], "") });
            let places = pack(&page.iter().map(|w| w.size).collect::<Vec<_>>(), 8);
            let i = next(page.len());
            let p = places[i];
            let [x, y, w, h] = p.cells();
            let (to, far) = nearest(&page, &page[i], 8, (x + w / 2.0, y + h / 2.0));
            let new = moved(&page, &page[i], to);
            let at = new.iter().position(|w| w.same(&page[i])).unwrap();
            assert!(far < 1e-3);
            assert_eq!(pack(&new.iter().map(|w| w.size).collect::<Vec<_>>(), 8)[at], p);
        }
    }

    #[test]
    fn what_cannot_be_shown_here_keeps_its_place_while_the_rest_is_arranged() {
        let page: Vec<Widget> = ["a", "b", "c", "d"].iter().map(|n| Widget::new(&KINDS[3], n)).collect();
        let absent = |w: &Widget| matches!(w.of.as_str(), "b" | "c");
        let order = |page: &[Widget]| page.iter().map(|w| w.of.clone()).collect::<String>();
        let shown = |names: &str| names.chars().map(|n| Widget::new(&KINDS[3], &n.to_string())).collect::<Vec<_>>();
        assert_eq!(order(&with_absent(&page, &shown("ad"), absent)), "abcd");
        assert_eq!(order(&with_absent(&page, &shown("da"), absent)), "dabc");
        // The one they followed is gone: first then, still in their order.
        assert_eq!(order(&with_absent(&page, &shown("d"), absent)), "bcd");
    }

    #[test]
    fn pulled_by_its_corner_it_has_the_nearest_of_its_sizes() {
        assert_eq!(nearest_size(&KINDS[0], 2.6, 2.7), (3, 3));
        assert_eq!(nearest_size(&KINDS[0], 1.9, 1.2), (2, 1));
        assert_eq!(nearest_size(&KINDS[1], 40.0, -3.0), (5, 2));
        assert_eq!(nearest_size(&KINDS[2], 1.7, 0.7), SLIM);
        assert_eq!(rows(&pack(&[(2, 2), (5, 2), (1, 1), (8, 2)], 8)), 4);
    }

    /// Nine low ones beside three cells by two fill the page's width and end where it ends; the tenth begins the next row.
    #[test]
    fn low_ones_fill_their_rows_whole() {
        let mut sizes = vec![(3, 2)];
        sizes.extend([SLIM; 10]);
        let places = pack(&sizes, 8);
        assert!(places[1..10].chunks(3).all(|row| (row[0].x, row[2].x + row[2].w) == (9, 24) && row[0].y == row[2].y));
        assert_eq!((rows(&places[..10]), places[10].x, places[10].y), (2, 0, 6));
    }
}
