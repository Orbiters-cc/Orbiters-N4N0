//! Films without a screen: a made-up desktop with windows drawn in it, a script of what happens there, and the frames side by side.
use orbiters_buddy::brain::{self, Plan};
use orbiters_buddy::buddy::Buddy;
use orbiters_buddy::draw::{Card, Figure, lit, shot};
use orbiters_buddy::prank::{Icon, Icons, Thing};
use orbiters_buddy::world::*;
use std::path::Path;

/// Made-up icons, as large as Windows has them: some at the left, as they are at first, and some where a person put them.
fn icons() -> Icons {
    let cell = p(76.0, 100.0);
    let of = (0..5).map(|k| p(40.0, 36.0 + k as f32 * cell.y)).chain((0..6).map(|k| p(40.0 + (9 + k % 2) as f32 * cell.x, 536.0 + (k / 2) as f32 * cell.y)));
    Icons { all: of.enumerate().map(|(k, mid)| Icon { id: 100 + k as u64, mid, half: 24.0 }).collect(), cell }
}

/// `at` seconds: what, with its numbers.
pub struct Cue {
    pub at: f32,
    pub words: Vec<String>,
}
pub fn read(script: &str) -> Vec<Cue> {
    script
        .split(';')
        .filter_map(|c| {
            let mut w = c.split_whitespace();
            Some(Cue { at: w.next()?.parse().expect("a time"), words: w.map(String::from).collect() })
        })
        .collect()
}
/// The kinds of pranks by name.
pub const PRANKS: [&str; 4] = ["pull", "nudge", "carry", "swap"];
/// What a cue wants it to do: "walk x", "sit", "sleep", "stand hobby", "go id", "lean|push left|right id pixels". A taskbar is 9.
pub fn plan(w: &[String], b: &Buddy, world: &World, edge: f32, id: &dyn Fn(f32) -> u64) -> Option<Plan> {
    let n = |k: usize| w.get(k).and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.0);
    let secs = 60.0;
    let at = b.base();
    Some(match w[0].as_str() {
        "walk" => Plan::Walk { x: n(1) },
        "sit" => Plan::Sit { secs },
        "sleep" => Plan::Sleep { secs },
        "stand" => Plan::Stand { hobby: brain::HOBBIES.iter().find(|h| Some(**h) == w.get(1).map(|s| s.as_str())).copied(), secs },
        "go" => {
            let ledges = world.ledges(b.size);
            let from = ledges.iter().position(|l| l.holds(at.x) && (l.y - at.y).abs() < 2.0)?;
            let to = ledges.iter().position(|l| if n(1) == 9.0 { matches!(l.on, On::Bar(_)) } else { l.on == On::Pane(id(n(1))) })?;
            Plan::Go { jumps: way(&ledges, from, to, at.x, b.size)? }
        }
        "lean" | "push" => {
            let left = w[1] == "left";
            let mut side = *world.sides(b.size).iter().find(|d| d.pane == id(n(2)) && d.left == left)?;
            if w[0] == "push" {
                Plan::Push { side, by: n(3) }
            } else {
                side.x += if left { edge } else { -edge } * b.size.hip;
                Plan::Lean { side, secs }
            }
        }
        _ => return None,
    })
}
struct Drag {
    pane: u64,
    v: P,
    left: f32,
}

pub fn desktop() -> World {
    World {
        screens: vec![Screen { id: 1, all: r(0.0, 0.0, 1600.0, 900.0), scale: 1.0 }],
        bars: vec![Bar { id: 9, r: r(0.0, 852.0, 1600.0, 900.0) }],
        panes: vec![Pane { id: 1, r: r(860.0, 470.0, 1290.0, 800.0), moves: true }, Pane { id: 2, r: r(180.0, 330.0, 640.0, 760.0), moves: true }],
    }
}

pub struct Film<'a> {
    pub figure: &'a mut Figure,
    pub card: &'a Card,
    pub buddy: Buddy,
    world: World,
    cues: Vec<Cue>,
    drags: Vec<Drag>,
    mouse: Option<P>,
    glide: Option<(P, P, f32, f32)>,
    /// To and fro: hip heights, times a second, and for how long.
    shake: Option<(P, f32, f32, f32)>,
    /// Since when it waits to be let out, as the app's window plays that.
    waits: Option<f32>,
    icons: Icons,
    /// Where each was before the avatar was at it.
    was: Vec<(Thing, P)>,
    pub t: f32,
}
impl<'a> Film<'a> {
    pub fn new(card: &'a Card, figure: &'a mut Figure, hip: f32, x: f32, script: &str) -> Self {
        let z = figure.size(hip);
        let world = desktop();
        let mut buddy = Buddy::new(7, z, p(x, 850.0), p(0.0, 0.0));
        buddy.sees(world.clone());
        // It stands there already.
        for _ in 0..200 {
            buddy.tick(&mut figure.player, 1.0 / 60.0);
        }
        Self { figure, card, buddy, world, cues: read(script), drags: vec![], mouse: None, glide: None, shake: None, waits: None, icons: icons(), was: vec![], t: 0.0 }
    }
    fn cue(&mut self, w: &[String]) {
        let n = |k: usize| w.get(k).and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.0);
        let b = &mut self.buddy;
        match w[0].as_str() {
            "lean" | "push" => {
                b.pushes = true;
                b.at_once(plan(w, b, &self.world, self.figure.player.ctx.edge(), &|k| k as u64).expect("that side"));
            }
            "walk" | "sit" | "sleep" | "stand" | "go" => b.at_once(plan(w, b, &self.world, 0.0, &|k| k as u64).expect("a way there")),
            "drag" => self.drags.push(Drag { pane: n(1) as u64, v: p(n(2), n(3)) * (1.0 / n(4)), left: n(4) }),
            "close" => self.world.panes.retain(|q| q.id != n(1) as u64),
            // From the place under it, hip heights: right, up.
            "mouse" => {
                let to = b.base() + p(n(1), -n(2)) * b.size.hip;
                self.glide = Some((self.mouse.unwrap_or(to), to, 0.0, n(3).max(1e-3)));
            }
            // At the pointer: "both", "left", "right" or "any"; "miss".
            "pounce" => {
                use orbiters_buddy::moves::Held;
                let by = [("both", Held::Both), ("left", Held::HandL), ("right", Held::HandR)].iter().find(|(k, _)| Some(*k) == w.get(1).map(String::as_str)).map(|q| q.1);
                b.pounce(by, w.iter().any(|k| k == "miss"));
            }
            "shake" => self.shake = self.mouse.map(|m| (m, n(1) * b.size.hip, n(2), n(3))),
            // "pull", "nudge", "carry" or "swap", chosen as it does it by itself.
            "prank" => {
                let kind = PRANKS.iter().position(|k| Some(*k) == w.get(1).map(String::as_str)).expect("a kind");
                (b.teases, b.only) = (true, Some(kind));
                b.at_once(Plan::Stand { hobby: None, secs: 60.0 });
                b.finds(&self.figure.player.ctx, &self.icons);
                assert!(b.pranks(), "none of these from here");
            }
            // The person has a button down there: "button x y", "button" up again. With "it" at what it holds.
            "button" => {
                b.down = w.len() > 1;
                if b.down {
                    let it = self.was.last().and_then(|(t, _)| match t {
                        Thing::Icon(id) => self.icons.all.iter().find(|i| i.id == *id).map(|i| i.mid),
                        Thing::Pane(id) => self.world.pane(*id).map(|q| p(0.5 * (q.r.x0 + q.r.x1), q.r.y0 + 16.0)),
                    });
                    self.mouse = if w[1] == "it" { it } else { Some(p(n(1), n(2))) };
                    self.glide = None;
                }
            }
            "calls" => b.may_tease(false, true),
            "to" => self.glide = Some((self.mouse.unwrap_or(p(n(1), n(2))), p(n(1), n(2)), 0.0, n(3).max(1e-3))),
            "waits" => self.waits = Some(self.t),
            "jumps" => (b.jumps, b.calm) = (true, true),
            "down" => b.press(&mut self.figure.player, self.mouse.expect("a mouse")),
            "up" => b.release(&mut self.figure.player),
            // Its place in the app's window: x, y, and pixels to its hips there.
            "home" if w.len() < 4 => b.go_home(Some(p(n(1), n(2)))),
            "home" => b.return_home(Place { at: p(n(1), n(2)), hip: n(3) }),
            "out" => *b = Buddy::from_home(7, b.size, self.world.clone(), Place { at: p(n(1), n(2)), hip: n(3) }, true),
            other => panic!("no cue {other}"),
        }
    }
    pub fn step(&mut self, dt: f32) {
        while self.cues.first().is_some_and(|c| c.at <= self.t) {
            let c = self.cues.remove(0);
            self.cue(&c.words);
        }
        for d in &mut self.drags {
            let k = dt.min(d.left);
            d.left -= k;
            if let Some(q) = self.world.panes.iter_mut().find(|q| q.id == d.pane) {
                q.r = q.r.moved(d.v.x * k, d.v.y * k);
            }
        }
        self.drags.retain(|d| d.left > 0.0);
        if let Some((a, b, t, secs)) = &mut self.glide {
            *t += dt;
            let k = (*t / *secs).min(1.0);
            self.mouse = Some(*a + (*b - *a) * k);
        }
        if let Some((at, far, often, left)) = &mut self.shake {
            *left -= dt;
            self.mouse = Some(*at + p(*far * (*left * *often * std::f32::consts::TAU).sin(), 0.0));
            if *left <= 0.0 {
                self.shake = None;
            }
        }
        self.buddy.sees(self.world.clone());
        self.buddy.pointer(self.mouse, dt);
        self.buddy.tick(&mut self.figure.player, dt);
        for m in self.buddy.moved.clone() {
            if let Some(q) = self.world.panes.iter_mut().find(|q| q.id == m.pane) {
                q.r = q.r.moved(m.x as f32 - q.r.x0, 0.0);
            }
        }
        for (t, at) in std::mem::take(&mut self.buddy.begins) {
            self.was.push((t, at.unwrap_or_default()));
        }
        self.buddy.kept = true;
        let drops: Vec<(u64, P)> = std::mem::take(&mut self.buddy.drops).iter().filter_map(|t| if let Thing::Icon(id) = t { Some((*id, self.was.iter().find(|w| w.0 == *t)?.1)) } else { None }).collect();
        for (id, at) in std::mem::take(&mut self.buddy.put).into_iter().chain(drops) {
            if let Some(i) = self.icons.all.iter_mut().find(|i| i.id == id) {
                i.mid = at;
            }
        }
        self.t += dt;
        if let Some(from) = self.waits {
            use orbiters_buddy::moves::{eager, lets_go};
            // Let go after a second and a half.
            let (t, waited) = (self.t - from, 1.5);
            self.figure.player.advance_with(0.0, |ctx| if t < waited { eager(ctx, t) } else { lets_go(ctx, waited, t - waited) });
        }
    }
    /// What `view` of the desktop shows, `w` by `h` pixels.
    pub fn picture(&mut self, view: R) -> Vec<u8> {
        let (w, h) = (view.w() as usize, view.h() as usize);
        let mut px = vec![0u8; w * h * 4];
        let mut fill = |b: R, c: [u8; 3]| {
            let b = b.moved(-view.x0, -view.y0);
            for y in b.y0.max(0.0) as usize..(b.y1.max(0.0) as usize).min(h) {
                for x in b.x0.max(0.0) as usize..(b.x1.max(0.0) as usize).min(w) {
                    px[(y * w + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        };
        fill(view, [74, 104, 128]);
        for (k, i) in self.icons.all.iter().enumerate() {
            let c = [[246, 196, 84], [120, 190, 240], [150, 214, 150], [236, 140, 140]][k % 4];
            fill(r(i.mid.x - 20.0, i.mid.y - 22.0, i.mid.x + 20.0, i.mid.y + 22.0), c.map(|v: i32| (v * 7 / 10) as u8));
            fill(r(i.mid.x - 17.0, i.mid.y - 19.0, i.mid.x + 17.0, i.mid.y + 19.0), c.map(|v| v as u8));
            fill(r(i.mid.x - 26.0, i.mid.y + 30.0, i.mid.x + 26.0, i.mid.y + 36.0), [236, 240, 244]);
        }
        for q in self.world.panes.iter().rev() {
            let q = q.r;
            fill(r(q.x0 - 1.0, q.y0 - 1.0, q.x1 + 1.0, q.y1 + 1.0), [60, 62, 68]);
            fill(q, [236, 238, 242]);
            fill(r(q.x0, q.y0, q.x1, q.y0 + 32.0), [250, 250, 252]);
            fill(r(q.x1 - 30.0, q.y0 + 10.0, q.x1 - 18.0, q.y0 + 22.0), [200, 80, 80]);
            for k in 0..((q.h() - 60.0) / 26.0) as i32 {
                fill(r(q.x0 + 20.0, q.y0 + 52.0 + 26.0 * k as f32, q.x0 + q.w() * if k % 3 == 2 { 0.5 } else { 0.85 }, q.y0 + 60.0 + 26.0 * k as f32), [205, 208, 216]);
            }
        }
        for b in &self.world.bars {
            fill(b.r, [32, 34, 40]);
        }
        let b = &self.buddy;
        let (corner, s) = shot(b.drawn(), b.base(), self.figure.player.rig.body.height);
        let light = lit(&self.figure.light, b.grounded());
        let c = self.card;
        let f = &mut *self.figure;
        if let Some(pic) = f.stage.taken(&c.device, &c.queue, &f.player, &light, &s) {
            let (pw, ph) = (s.page[0] as i32, s.page[1] as i32);
            for y in 0..ph {
                for x in 0..pw {
                    let (tx, ty) = (corner[0] + x - view.x0 as i32, corner[1] + y - view.y0 as i32);
                    if tx < 0 || ty < 0 || tx >= w as i32 || ty >= h as i32 {
                        continue;
                    }
                    let q = &pic[((y * pw + x) * 4) as usize..][..4];
                    let o = &mut px[((ty * w as i32 + tx) * 4) as usize..][..4];
                    for k in 0..3 {
                        o[k] = (u32::from(q[k]) + u32::from(o[k]) * (255 - u32::from(q[3])) / 255).min(255) as u8;
                    }
                }
            }
        }
        if let Some(m) = self.mouse {
            // Windows' arrow, as large as it is there: white, with a black edge.
            const ARROW: [&str; 19] = ["#", "##", "#.#", "#..#", "#...#", "#....#", "#.....#", "#......#", "#.......#", "#........#", "#.........#", "#......#####", "#...#..#", "#..##..#", "#.#  #..#", "##   #..#", "#     #..#", "      #..#", "       ##"];
            for (dy, line) in ARROW.iter().enumerate() {
                for (dx, c) in line.bytes().enumerate().filter(|(_, c)| *c != b' ') {
                    let (x, y) = (m.x as i32 + dx as i32 - view.x0 as i32, m.y as i32 + dy as i32 - view.y0 as i32);
                    if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                        let v = if c == b'#' { 10 } else { 250 };
                        px[((y * w as i32 + x) * 4) as usize..][..4].copy_from_slice(&[v, v, v, 255]);
                    }
                }
            }
        }
        px
    }
}

/// Frames from `from` on, `every` seconds, `n` of them in rows of `columns`; each a part of the desktop round the avatar, or `view` of it.
#[allow(clippy::too_many_arguments)]
pub fn sheet(f: &mut Film, out: &Path, from: f32, every: f32, n: usize, columns: usize, cell: (usize, usize), view: Option<R>) {
    let rows = n.div_ceil(columns);
    let (cw, ch) = view.map_or(cell, |v| (v.w() as usize, v.h() as usize));
    let mut all = vec![255u8; cw * columns * ch * rows * 4];
    const DT: f32 = 1.0 / 60.0;
    for k in 0..n {
        while f.t + 1e-4 < from + every * k as f32 {
            f.step(DT.min(from + every * k as f32 - f.t));
        }
        let b = f.buddy.base();
        let v = view.unwrap_or_else(|| {
            let (x, y) = ((b.x - cw as f32 * 0.5).round(), (b.y - ch as f32 * 0.76).round());
            r(x, y, x + cw as f32, y + ch as f32)
        });
        let pic = f.picture(v);
        for y in 0..ch {
            let to = ((k / columns * ch + y) * cw * columns + k % columns * cw) * 4;
            all[to..to + cw * 4].copy_from_slice(&pic[y * cw * 4..][..cw * 4]);
            // A line between the pictures.
            all[to..to + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
        println!("{:>5.2} {:<14} {:>7.1} {:>7.1}", f.t, f.buddy.doing.name(), b.x, b.y);
    }
    write_png(out, &all, (cw * columns) as u32, (ch * rows) as u32);
}

pub fn write_png(p: &Path, rgba: &[u8], w: u32, h: u32) {
    if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).expect("folder");
    }
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(p).expect("a file")), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.write_header().and_then(|mut w| w.write_image_data(rgba)).expect("png");
}
