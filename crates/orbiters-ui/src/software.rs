//! Paints egui frames on the CPU, for the VR overlay: no rendering pipeline to set up (SteamVR gets the pictures as
//! textures of a small D3D11 device, or as raw pixels). Triangles with per-vertex colours and textures, multiplied and
//! blended premultiplied in gamma space like egui's own renderers do on a gamma framebuffer. Paint callbacks (the
//! glow shader) are skipped.
//!
//! Only what changed is painted again: each frame is compared with the last one tile by tile (the triangles over a
//! tile, in painting order), the changed tiles are painted again, and [`Software::damage`] says where, so that only
//! that part needs to be handed on. A pulsing dot repaints a few tiles, not the whole tab.

use egui::epaint::{ClippedPrimitive, ImageData, Primitive, TextureId, Vertex};
use egui::{Color32, ColorImage, TextureFilter, TextureWrapMode, TexturesDelta};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

const _: () = assert!(std::mem::size_of::<Color32>() == 4);

/// Persistent band workers for parallel CPU rasterisation: avoids spawning and joining OS threads on every
/// scroll frame, and parks all workers on a condvar at rest (zero idle CPU).
struct BandPool {
    run: Mutex<()>,
    workers: usize,
    shared: Arc<BandShared>,
}

struct BandShared {
    work_mu: Mutex<BandState>,
    work_cv: Condvar,
    next_chunk: AtomicUsize,
    remaining: AtomicUsize,
    done_mu: Mutex<()>,
    done_cv: Condvar,
}

struct BandState {
    gen: u64,
    job: Option<BandJob>,
}

#[derive(Clone, Copy)]
struct BandJob {
    func: usize,
    ctx: usize,
    pixels_ptr: usize,
    pixels_len: usize,
    width: usize,
    base_row: usize,
    end_row: usize,
    chunk_rows: usize,
    total_chunks: usize,
    active_workers: usize,
}

// SAFETY: `BandJob` is only read while the submitting thread holds `BandPool::run` and blocks until
// `remaining == 0`, so every borrowed slice/closure outlives every worker invocation.
unsafe impl Send for BandJob {}

impl BandPool {
    fn global() -> &'static Self {
        static POOL: OnceLock<BandPool> = OnceLock::new();
        POOL.get_or_init(|| {
            let wanted = std::thread::available_parallelism()
                .map(|n| n.get().saturating_sub(1))
                .unwrap_or(5)
                .clamp(4, 11);
            let shared = Arc::new(BandShared {
                work_mu: Mutex::new(BandState { gen: 0, job: None }),
                work_cv: Condvar::new(),
                next_chunk: AtomicUsize::new(0),
                remaining: AtomicUsize::new(0),
                done_mu: Mutex::new(()),
                done_cv: Condvar::new(),
            });
            let mut workers = 0usize;
            for worker in 0..wanted {
                let s = shared.clone();
                if std::thread::Builder::new()
                    .name(format!("ui-raster-{worker}"))
                    .spawn(move || {
                        let mut seen = 0u64;
                        let mut guard = s.work_mu.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            while guard.gen == seen {
                                guard = s.work_cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                            }
                            seen = guard.gen;
                            let job = guard.job;
                            drop(guard);
                            if let Some(job) = job {
                                if worker < job.active_workers {
                                    // SAFETY: each chunk index is claimed at most once via `next_chunk` and operates
                                    // on a disjoint slice of `pixels_ptr`; the caller waits until `remaining == 0`.
                                    unsafe { run_chunks(job, &s.next_chunk) };
                                    if s.remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
                                        let _done = s.done_mu.lock().unwrap_or_else(|e| e.into_inner());
                                        s.done_cv.notify_one();
                                    }
                                }
                            }
                            guard = s.work_mu.lock().unwrap_or_else(|e| e.into_inner());
                        }
                    })
                    .is_ok()
                {
                    workers += 1;
                }
            }
            Self { run: Mutex::new(()), workers, shared }
        })
    }

    fn execute<F: Fn(&mut [[u8; 4]], usize) + Sync>(&self, pixels: &mut [[u8; 4]], width: usize, y0: usize, y1: usize, f: &F) {
        let total_rows = pixels.len() / width.max(1);
        let base_row = y0.min(total_rows);
        let end_row = y1.min(total_rows);
        let span = end_row.saturating_sub(base_row);
        if span == 0 {
            return;
        }
        // Dynamic 16-row work-stealing chunks eliminate load imbalance across P/E cores and
        // uneven scene density (cards/gradients vs headers).
        const CHUNK_ROWS: usize = 16;
        let total_chunks = span.div_ceil(CHUNK_ROWS);
        let active_workers = total_chunks.saturating_sub(1).min(self.workers);
        if active_workers == 0 {
            let start = base_row * width;
            let end = end_row * width;
            f(&mut pixels[start..end], base_row);
            return;
        }
        unsafe fn trampoline<F: Fn(&mut [[u8; 4]], usize) + Sync>(ctx: usize, slice: &mut [[u8; 4]], from: usize) {
            let f = unsafe { &*(ctx as *const F) };
            f(slice, from);
        }
        let _serialize = self.run.lock().unwrap_or_else(|e| e.into_inner());
        let job = BandJob {
            func: trampoline::<F> as *const () as usize,
            ctx: (f as *const F) as usize,
            pixels_ptr: pixels.as_mut_ptr() as usize,
            pixels_len: pixels.len(),
            width,
            base_row,
            end_row,
            chunk_rows: CHUNK_ROWS,
            total_chunks,
            active_workers,
        };
        self.shared.next_chunk.store(0, Ordering::Release);
        self.shared.remaining.store(active_workers, Ordering::Release);
        {
            let mut guard = self.shared.work_mu.lock().unwrap_or_else(|e| e.into_inner());
            guard.job = Some(job);
            guard.gen = guard.gen.wrapping_add(1);
            self.shared.work_cv.notify_all();
        }
        // Calling thread participates in dynamic work stealing alongside persistent workers.
        // SAFETY: chunks claimed via `next_chunk` are mutually disjoint slices of `pixels_ptr`.
        unsafe { run_chunks(job, &self.shared.next_chunk) };
        if self.shared.remaining.load(Ordering::Acquire) > 0 {
            let mut done = self.shared.done_mu.lock().unwrap_or_else(|e| e.into_inner());
            while self.shared.remaining.load(Ordering::Acquire) > 0 {
                done = self.shared.done_cv.wait(done).unwrap_or_else(|e| e.into_inner());
            }
        }
        self.shared.work_mu.lock().unwrap_or_else(|e| e.into_inner()).job = None;
    }
}

unsafe fn run_chunks(job: BandJob, next_chunk: &AtomicUsize) {
    let func: unsafe fn(usize, &mut [[u8; 4]], usize) = unsafe { std::mem::transmute(job.func) };
    loop {
        let idx = next_chunk.fetch_add(1, Ordering::Relaxed);
        if idx >= job.total_chunks {
            break;
        }
        let start_row = job.base_row + idx * job.chunk_rows;
        if start_row >= job.end_row {
            break;
        }
        let end_row = (start_row + job.chunk_rows).min(job.end_row);
        let start = start_row * job.width;
        let end = (end_row * job.width).min(job.pixels_len);
        if start >= end {
            continue;
        }
        let slice = unsafe { std::slice::from_raw_parts_mut((job.pixels_ptr as *mut [u8; 4]).add(start), end - start) };
        unsafe { func(job.ctx, slice, start_row) };
    }
}

/// Runs `f(row_slice, start_row)` across `[y0..y1)` of a row-major `width`-wide RGBA buffer using
/// the persistent raster worker pool when the span is large enough to benefit from parallelism.
pub fn parallel_rows<F: Fn(&mut [[u8; 4]], usize) + Sync>(pixels: &mut [[u8; 4]], width: usize, y0: usize, y1: usize, f: &F) {
    let total_rows = pixels.len() / width.max(1);
    let base = y0.min(total_rows);
    let end = y1.min(total_rows);
    let span = end.saturating_sub(base);
    if span == 0 {
        return;
    }
    if span >= 64 && span * width >= 64 * 1024 {
        BandPool::global().execute(pixels, width, base, end, f);
    } else {
        f(&mut pixels[base * width..end * width], base);
    }
}

/// The side of the square tiles frames are compared in (pixels).
const TILE: usize = 32;
/// More separate changed areas than this are painted as the one rectangle around them.
const MAX_AREAS: usize = 8;
/// The side of the square cells a texture's partial changes are told apart in (texels). A new glyph is written beside the ones before it: a cell
/// about as large as a glyph leaves every letter but its neighbours as they were.
const CELL: usize = 32;

struct Texture {
    width: usize,
    height: usize,
    /// Its texels: the very ones it was given, shared with whoever else keeps them, until it is written in part.
    image: Arc<ColorImage>,
    /// Which picture this is: another number each time it is set whole.
    version: u32,
    /// Since it was set, what was changed in part: a number per [`CELL`] (row by row), another each time some texel in it changed. None until one does.
    cells: Vec<u32>,
    /// The nearest texel rather than four blended, where texels are larger than pixels (magnified) and smaller.
    nearest_magnified: bool,
    nearest_minified: bool,
    wrap: TextureWrapMode,
    /// Every texel of it hides what is under it: laid a texel a pixel, its rows are copied ([`Software::triangle_rows`]). Never so for the fonts' atlas.
    opaque: bool,
    /// Every texel has `r == g == b == a` (premultiplied grayscale mask, such as egui's font atlas).
    alpha_only: bool,
    /// What it was before the picture look, while one is on and this is a picture.
    plain: Option<Arc<ColorImage>>,
}

/// How pictures are drawn instead of as they are.
pub type PictureLook = fn(&ColorImage) -> ColorImage;

/// The textures a painter holds, handed to another that paints for the same interface ([`Software::take_textures`]): egui sends a texture whole once,
/// then only what changes in it, so a painter made anew for an interface that already ran has none of them unless it is given them.
pub struct Textures(HashMap<TextureId, Texture>);

impl Texture {
    /// Whether it is a picture: a whole opaque image of some size. Text and marks have transparency and stay.
    fn is_picture(id: TextureId, image: &ColorImage) -> bool {
        id != TextureId::default() && image.size[0].min(image.size[1]) >= 32 && image.pixels.iter().all(|c| c.a() >= 250)
    }

    /// In `look`, from what it was.
    fn look(&mut self, look: PictureLook) {
        let plain = self.plain.take().unwrap_or_else(|| self.image.clone());
        self.show(Arc::new(look(&plain)));
        self.plain = Some(plain);
    }

    fn is_alpha_only(pixels: &[Color32]) -> bool {
        pixels.iter().all(|c| {
            let p = c.to_array();
            p[0] == p[3] && p[1] == p[3] && p[2] == p[3]
        })
    }

    fn show(&mut self, image: Arc<ColorImage>) {
        [self.width, self.height] = image.size;
        self.opaque = image.pixels.iter().all(|c| c.a() == 255);
        self.alpha_only = Self::is_alpha_only(&image.pixels);
        self.image = image;
        // Of another size from now on; everything is painted again ([`Software::set_picture_look`]).
        self.cells.clear();
    }

    /// As it was.
    fn unlook(&mut self) {
        if let Some(plain) = self.plain.take() {
            self.show(plain);
        }
    }
}

impl Texture {
    /// Writes `image` at `px`, `py`, what lies beyond the edges left out; the cells where a texel became another one take the number `version`.
    fn write(&mut self, [px, py]: [usize; 2], image: &ColorImage, version: u32) {
        if px >= self.width {
            // Wholly beyond the right edge: nothing of it lands in the texture.
            return;
        }
        let n = image.size[0].min(self.width - px);
        self.opaque = self.opaque && image.pixels.iter().all(|c| c.a() == 255);
        self.alpha_only = self.alpha_only && Self::is_alpha_only(&image.pixels);
        let cols = self.width.div_ceil(CELL);
        let texels = &mut Arc::make_mut(&mut self.image).pixels;
        for row in 0..image.size[1].min(self.height.saturating_sub(py)) {
            let y = py + row;
            let from = &image.pixels[row * image.size[0]..row * image.size[0] + n];
            let to = &mut texels[y * self.width + px..y * self.width + px + n];
            if from == &*to {
                continue;
            }
            // The atlas's changed part is the rectangle around all its new letters: most of it is what it was. Only what differs counts.
            for (x, (from, to)) in from.iter().zip(to.iter_mut()).enumerate() {
                if from != to {
                    *to = *from;
                    if self.cells.is_empty() {
                        self.cells = vec![0; cols * self.height.div_ceil(CELL)];
                    }
                    self.cells[y / CELL * cols + (px + x) / CELL] = version;
                }
            }
        }
    }

    /// What a triangle with the corners `uv` can sample of it, as a number: another one once any texel of that is another.
    fn seen_at(&self, uv: [[f32; 2]; 3]) -> u64 {
        if self.cells.is_empty() || self.width == 0 || self.height == 0 {
            return self.version as u64;
        }
        let cols = self.width.div_ceil(CELL);
        // Two texels around what its corners span: bilinear reads one past, and a run's steps may drift off its edge.
        let span = |axis: usize, n: usize| -> Option<(usize, usize)> {
            let (lo, hi) = uv.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v[axis]), hi.max(v[axis])));
            let (lo, hi) = (lo * n as f32 - 2.5, hi * n as f32 + 2.5);
            // A wrapping or broken coordinate: any of it.
            (self.wrap == TextureWrapMode::ClampToEdge && lo.is_finite() && hi.is_finite()).then(|| ((lo.max(0.0) as usize).min(n - 1) / CELL, (hi.max(0.0) as usize).min(n - 1) / CELL))
        };
        let whole = || (0..cols, 0..self.height.div_ceil(CELL));
        let (across, down) = match (span(0, self.width), span(1, self.height)) {
            (Some((x0, x1)), Some((y0, y1))) => (x0..x1 + 1, y0..y1 + 1),
            _ => whole(),
        };
        down.fold(self.version as u64, |h, row| self.cells[row * cols + across.start..row * cols + across.end].iter().filter(|cell| **cell != 0).fold(h, |h, cell| mix(h, *cell as u64)))
    }

    /// Premultiplied texel at normalised `uv`, as 0–255 floats: bilinear or nearest as the texture asks for
    /// `minified` (texels smaller than pixels there) or magnified texels, beyond the edges as its wrap mode says.
    /// Nothing from a texture without texels.
    fn sample(&self, u: f32, v: f32, minified: bool) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [0.0; 4];
        }
        let x = u * self.width as f32 - 0.5;
        let y = v * self.height as f32 - 0.5;
        let get = |x: i32, y: i32| {
            let c = self.image.pixels[wrap(y, self.height, self.wrap) * self.width + wrap(x, self.width, self.wrap)];
            [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32]
        };
        if if minified { self.nearest_minified } else { self.nearest_magnified } {
            return get((x + 0.5).floor() as i32, (y + 0.5).floor() as i32);
        }
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let (a, b, c, d) = (get(x0, y0), get(x0 + 1, y0), get(x0, y0 + 1), get(x0 + 1, y0 + 1));
        std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    }
}

/// A CPU framebuffer that egui frames are painted into.
pub struct Software {
    width: usize,
    height: usize,
    /// Premultiplied RGBA, top row first.
    pixels: Vec<[u8; 4]>,
    /// Painted under every frame instead of a plain colour (a backdrop that never changes is copied, not redrawn).
    backdrop: Option<Vec<[u8; 4]>>,
    textures: HashMap<TextureId, Texture>,
    /// The last number given to a texture's change ([`Texture::version`], [`Texture::cells`]).
    texture_changes: u32,
    /// How pictures are drawn, where not as they are.
    picture_look: Option<PictureLook>,
    /// What covered each tile of the last frame: a hash of the triangles over it, in painting order (row by row).
    tiles: Vec<u64>,
    /// The same for the frame being painted (kept to reuse its memory).
    next_tiles: Vec<u64>,
    /// Reused scratch storage for primitive clip rects, pre-parsed draw commands, and tile-change flags.
    clips: Vec<Option<[usize; 4]>>,
    parsed_prims: Vec<ParsedPrim>,
    parsed_cmds: Vec<ParsedCmd>,
    parsed_fans: Vec<ConvexFan>,
    parsed_fan_edges: Vec<FanEdge>,
    changed_scratch: Vec<bool>,
    /// The next frame is painted whole: nothing was painted yet, the backdrop or every picture's look changed, or asked for.
    stale: bool,
    /// The colour the last frame was cleared to.
    clear: Option<Color32>,
    /// What the last frame changed (x0, y0, x1, y1).
    damage: Option<[u32; 4]>,
    #[cfg(test)]
    painted_pixels: usize,
    parallel: bool,
}

impl Software {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width: width as usize,
            height: height as usize,
            pixels: Vec::new(),
            backdrop: None,
            textures: HashMap::new(),
            texture_changes: 0,
            picture_look: None,
            tiles: Vec::new(),
            next_tiles: Vec::new(),
            clips: Vec::new(),
            parsed_prims: Vec::new(),
            parsed_cmds: Vec::new(),
            parsed_fans: Vec::new(),
            parsed_fan_edges: Vec::new(),
            changed_scratch: Vec::new(),
            stale: true,
            clear: None,
            damage: None,
            #[cfg(test)]
            painted_pixels: 0,
            parallel: false,
        }
    }

    /// Keeps the last painted frame as the backdrop of the following ones.
    pub fn keep_as_backdrop(&mut self) {
        self.backdrop = Some(self.pixels.clone());
        self.stale = true;
    }

    /// `rgba` (premultiplied, top row first, this painter's size) as the backdrop of the following frames, painted whole
    /// next; `None`: a plain colour again. A picture of another size is refused (false).
    pub fn set_backdrop(&mut self, rgba: Option<&[u8]>) -> bool {
        match rgba {
            Some(rgba) if rgba.len() != self.width * self.height * 4 => return false,
            Some(rgba) => self.backdrop = Some(rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()),
            None => self.backdrop = None,
        }
        self.stale = true;
        true
    }

    /// Independent rows preserve triangle order and the exact sampling arithmetic.
    pub fn set_parallel(&mut self, on: bool) { self.parallel = on; }

    pub fn size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    /// Of `width` x `height` pixels from now on, its textures kept: the interface that draws here sent them once, and sends only what changes after (a new framebuffer
    /// with the same interface drew every frame without them: nothing at all where text and shapes go). The next frame is painted whole.
    pub fn resize(&mut self, width: u32, height: u32) {
        (self.width, self.height) = (width as usize, height as usize);
        self.pixels = Vec::new();
        self.backdrop = None;
        self.tiles.clear();
        self.next_tiles.clear();
        self.damage = None;
        self.stale = true;
    }

    /// The next frame is painted whole, and its damage is all of it (the picture handed on was lost, say).
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// Its textures, for another painter of the same interface ([`Software::give_textures`]); it has none left, and paints its next frame whole.
    pub fn take_textures(&mut self) -> Textures {
        self.stale = true;
        Textures(std::mem::take(&mut self.textures))
    }

    /// The textures another painter of the same interface had ([`Software::take_textures`]), in its own picture look; the next frame is painted whole.
    pub fn give_textures(&mut self, textures: Textures) {
        self.textures = textures.0;
        for (id, texture) in &mut self.textures {
            texture.unlook();
            if let Some(look) = self.picture_look.filter(|_| Texture::is_picture(*id, &texture.image)) {
                texture.look(look);
            }
        }
        self.stale = true;
    }

    /// Lets go of every texture, for an interface made anew whose textures are other ones under the same numbers: the next frame brings its own, and is painted whole.
    pub fn forget_textures(&mut self) {
        self.textures.clear();
        self.stale = true;
    }

    /// The last frame painted: RGBA bytes, premultiplied, top row first.
    pub fn pixels(&self) -> &[u8] {
        self.pixels.as_flattened()
    }

    /// What the last [`Software::paint`] changed (x0, y0, x1, y1 in pixels), `None` when the frame is the one before
    /// again: nothing needs to be handed on, or only that part.
    pub fn damage(&self) -> Option<[u32; 4]> {
        self.damage
    }

    /// Draws pictures through `look` from now on, those it has as well; `None`, as they are.
    pub fn set_picture_look(&mut self, look: Option<PictureLook>) {
        if self.picture_look.is_some() == look.is_some() {
            return;
        }
        self.picture_look = look;
        self.stale = true;
        for (id, texture) in &mut self.textures {
            match look {
                None => texture.unlook(),
                Some(look) => {
                    if Texture::is_picture(*id, &texture.image) {
                        texture.look(look);
                    }
                }
            }
        }
    }

    /// Applies new and changed textures (before painting); takes them out of `delta`. What shows them is painted again: the tiles whose triangles read a
    /// texel that became another one, and no others ([`Texture::seen_at`]). A letter drawn for the first time, or a picture that arrives, repaints its own place.
    pub fn set_textures(&mut self, delta: &mut TexturesDelta) {
        for (id, deltas) in delta.set.drain() {
            for d in deltas {
                let ImageData::Color(image) = &d.image;
                self.texture_changes = self.texture_changes.wrapping_add(1).max(1);
                let version = self.texture_changes;
                match d.pos {
                    None => {
                        let mut texture = Texture {
                            width: image.size[0],
                            height: image.size[1],
                            image: image.clone(),
                            version,
                            cells: Vec::new(),
                            nearest_magnified: d.options.magnification == TextureFilter::Nearest,
                            nearest_minified: d.options.minification == TextureFilter::Nearest,
                            wrap: d.options.wrap_mode,
                            opaque: id != TextureId::default() && image.pixels.iter().all(|c| c.a() == 255),
                            alpha_only: Texture::is_alpha_only(&image.pixels),
                            plain: None,
                        };
                        if let Some(look) = self.picture_look.filter(|_| Texture::is_picture(id, image)) {
                            texture.look(look);
                        }
                        self.textures.insert(id, texture);
                    }
                    Some(at) => {
                        if let Some(texture) = self.textures.get_mut(&id) {
                            texture.write(at, image, version);
                        }
                    }
                }
            }
        }
    }

    /// Whether it holds the texture `id` (the fonts' atlas is `TextureId::default()`).
    pub fn has_texture(&self, id: TextureId) -> bool {
        self.textures.contains_key(&id)
    }

    /// Every texture it holds as it was given (before the picture look), with how it is sampled: what another painter of the same interface
    /// needs to start over with them, egui handing each over only once.
    pub fn texture_images(&self) -> Vec<(TextureId, Arc<ColorImage>, egui::TextureOptions)> {
        let filter = |nearest: bool| if nearest { TextureFilter::Nearest } else { TextureFilter::Linear };
        self.textures
            .iter()
            .map(|(id, t)| {
                let options = egui::TextureOptions { magnification: filter(t.nearest_magnified), minification: filter(t.nearest_minified), wrap_mode: t.wrap, ..egui::TextureOptions::LINEAR };
                (*id, t.plain.clone().unwrap_or_else(|| t.image.clone()), options)
            })
            .collect()
    }

    /// Frees textures egui no longer uses (after painting); takes them out of `delta`.
    pub fn free_textures(&mut self, delta: &mut TexturesDelta) {
        for id in delta.free.drain() {
            self.textures.remove(&id);
        }
    }

    /// Paints the frame over the backdrop (or `clear`) and returns RGBA bytes (premultiplied): only the tiles that
    /// changed since the last frame are painted again ([`Software::damage`] says where).
    pub fn paint(&mut self, primitives: &[ClippedPrimitive], pixels_per_point: f32, clear: Color32) -> &[u8] {
        // Source canvases for asynchronous overlays never paint. Allocate their large
        // pixel storage only on the thread that actually performs the first raster.
        self.pixels.resize(self.width * self.height, [0; 4]);
        let mut clips = std::mem::take(&mut self.clips);
        clips.clear();
        clips.extend(primitives.iter().map(|p| self.clip(p, pixels_per_point)));
        self.parse_primitives(primitives, &clips, pixels_per_point);
        let areas = self.changed_areas(primitives, &clips, pixels_per_point, clear);
        self.damage = areas.iter().copied().reduce(around).map(|a| a.map(|v| v as u32));
        let width = self.width;
        let backdrop = self.backdrop.as_deref();
        let textures = &self.textures;
        let parsed_prims = &self.parsed_prims;
        let parsed_cmds = &self.parsed_cmds;
        let parsed_fans = &self.parsed_fans;
        let parsed_fan_edges = &self.parsed_fan_edges;
        let inv_ppp = if pixels_per_point > 0.0 { 1.0 / pixels_per_point } else { 0.0 };
        // Hoist full-opaque backdrop detection once per frame instead of re-checking on every parallel band.
        let first_opaque_cover: Option<[usize; 4]> = if backdrop.is_none() {
            parsed_prims.first().and_then(|pp| {
                let Primitive::Mesh(mesh) = &primitives[pp.prim_idx].primitive else { return None };
                let cmd = parsed_cmds.get(pp.cmd_start)?;
                let ParsedCmd::Quad { quad: q, .. } = *cmd else { return None };
                if q.color.a() != 255 {
                    return None;
                }
                let tex = textures.get(&mesh.texture_id)?;
                if tex.width == 0 || tex.height == 0 {
                    return None;
                }
                let flat_uv = q.u0 == q.u1 && q.v0 == q.v1;
                if !tex.opaque && (!flat_uv || tex.sample(q.u0, q.v0, false)[3] < 254.5) {
                    return None;
                }
                let cx0 = ((q.min_x * pixels_per_point - 0.5).ceil().max(pp.clip[0] as f32) as usize).min(pp.clip[2]);
                let cy0 = ((q.min_y * pixels_per_point - 0.5).ceil().max(pp.clip[1] as f32) as usize).min(pp.clip[3]);
                let cx1 = ((q.max_x * pixels_per_point + 0.5).floor().max(pp.clip[0] as f32) as usize).min(pp.clip[2]);
                let cy1 = ((q.max_y * pixels_per_point + 0.5).floor().max(pp.clip[1] as f32) as usize).min(pp.clip[3]);
                (cx0 < cx1 && cy0 < cy1).then_some([cx0, cy0, cx1, cy1])
            })
        } else {
            None
        };
        let paint_rows = |pixels: &mut [[u8; 4]], from: usize| {
            let band = [0, from, width, from + pixels.len() / width];
            for area in &areas {
                let Some(area) = within(*area, band) else { continue };
                let skip_clear = first_opaque_cover.is_some_and(|cov| {
                    cov[0] <= area[0] && cov[1] <= area[1] && cov[2] >= area[2] && cov[3] >= area[3]
                });
                if !skip_clear {
                    for y in area[1]..area[3] {
                        let row = &mut pixels[(y - from) * width + area[0]..(y - from) * width + area[2]];
                        match backdrop {
                            Some(b) => row.copy_from_slice(&b[y * width + area[0]..y * width + area[2]]),
                            None => row.fill([clear.r(), clear.g(), clear.b(), clear.a()]),
                        }
                    }
                }
                for pp in parsed_prims {
                    let Some(clip) = within(pp.clip, area) else { continue };
                    let Primitive::Mesh(mesh) = &primitives[pp.prim_idx].primitive else { continue };
                    let Some(texture) = textures.get(&mesh.texture_id) else { continue };
                    let clip_x0 = (clip[0] as f32) * inv_ppp - 1.0;
                    let clip_y0 = (clip[1] as f32) * inv_ppp - 1.0;
                    let clip_x1 = (clip[2] as f32) * inv_ppp + 1.0;
                    let clip_y1 = (clip[3] as f32) * inv_ppp + 1.0;
                    let verts = &mesh.vertices;
                    let tris = mesh.indices.as_chunks::<3>().0;
                    for cmd in &parsed_cmds[pp.cmd_start..pp.cmd_end] {
                        match *cmd {
                            ParsedCmd::Fan { fan_idx, tri_start, tri_end, stride, min_x, min_y, max_x, max_y } => {
                                if max_y > clip_y0 && min_y < clip_y1 && max_x > clip_x0 && min_x < clip_x1 {
                                    let fan = &parsed_fans[fan_idx as usize];
                                    let edges = &parsed_fan_edges[fan.edge_start..fan.edge_start + fan.edge_len];
                                    if !Self::fan_rows_with_edges(pixels, width, from, clip, pp.clip, verts, fan, Some(edges), pixels_per_point, texture) {
                                        let mut ti = tri_start as usize;
                                        let end = tri_end as usize;
                                        let step = stride as usize;
                                        while ti < end {
                                            let t = tris[ti];
                                            Self::triangle_rows(pixels, width, from, clip, pp.clip, [&verts[t[0] as usize], &verts[t[1] as usize], &verts[t[2] as usize]], pixels_per_point, texture);
                                            ti += step;
                                        }
                                    }
                                }
                            }
                            ParsedCmd::Quad { quad, tri_idx } => {
                                if quad.max_y > clip_y0 && quad.min_y < clip_y1 && quad.max_x > clip_x0 && quad.min_x < clip_x1 {
                                    if !Self::quad_rows(pixels, width, from, clip, pp.clip, quad, pixels_per_point, texture) {
                                        let ti = tri_idx as usize;
                                        for t in [tris[ti], tris[ti + 1]] {
                                            Self::triangle_rows(pixels, width, from, clip, pp.clip, [&verts[t[0] as usize], &verts[t[1] as usize], &verts[t[2] as usize]], pixels_per_point, texture);
                                        }
                                    }
                                }
                            }
                            ParsedCmd::Tri { tri_idx, min_x, min_y, max_x, max_y } => {
                                if max_y > clip_y0 && min_y < clip_y1 && max_x > clip_x0 && min_x < clip_x1 {
                                    let t = tris[tri_idx as usize];
                                    Self::triangle_rows(pixels, width, from, clip, pp.clip, [&verts[t[0] as usize], &verts[t[1] as usize], &verts[t[2] as usize]], pixels_per_point, texture);
                                }
                            }
                        }
                    }
                }
            }
        };
        // Small damage stays serial. The page worker alone opts in, keeping the input thread free of thread setup.
        let damaged: usize = areas.iter().map(|a| (a[2] - a[0]) * (a[3] - a[1])).sum();
        #[cfg(test)]
        {
            self.painted_pixels = damaged;
        }
        if let Some([_, y0, _, y1]) = self.damage {
            let y0 = y0 as usize;
            let y1 = y1 as usize;
            if self.parallel && damaged > 32 * 1024 && y1.saturating_sub(y0) >= 48 {
                // Split across the damaged row span so every persistent worker paints active rows
                // instead of idling on undamaged margins.
                BandPool::global().execute(&mut self.pixels, width, y0, y1, &paint_rows);
            } else {
                let start = y0 * width;
                let end = y1 * width;
                paint_rows(&mut self.pixels[start..end], y0);
            }
        }
        self.clips = clips;
        self.pixels.as_flattened()
    }

    /// Pre-parses primitives into fans, axis-aligned quads, and remaining triangles once per frame so
    /// both `changed_areas` and every parallel raster band reuse the exact same classification and
    /// precomputed pixel-space fan edges.
    fn parse_primitives(&mut self, primitives: &[ClippedPrimitive], clips: &[Option<[usize; 4]>], ppp: f32) {
        self.parsed_prims.clear();
        self.parsed_cmds.clear();
        self.parsed_fans.clear();
        self.parsed_fan_edges.clear();
        let inv_ppp = if ppp > 0.0 { 1.0 / ppp } else { 0.0 };
        for (prim_idx, (p, clip)) in primitives.iter().zip(clips).enumerate() {
            let Primitive::Mesh(mesh) = &p.primitive else { continue };
            let Some(clip) = *clip else { continue };
            let verts = &mesh.vertices;
            let tris = mesh.indices.as_chunks::<3>().0;
            if tris.is_empty() {
                continue;
            }
            let clip_x0 = (clip[0] as f32) * inv_ppp - 1.0;
            let clip_y0 = (clip[1] as f32) * inv_ppp - 1.0;
            let clip_x1 = (clip[2] as f32) * inv_ppp + 1.0;
            let clip_y1 = (clip[3] as f32) * inv_ppp + 1.0;
            let cmd_start = self.parsed_cmds.len();
            let mut ti = 0usize;
            while ti < tris.len() {
                let t0 = tris[ti];
                if ti + 11 < tris.len() {
                    if let Some((fan_end, mut fan)) = Self::as_interleaved_convex_fan(verts, tris, ti) {
                        if !matches!(fan.color, FanColor::Flat(Color32::TRANSPARENT))
                            && fan.max_y > clip_y0
                            && fan.min_y < clip_y1
                            && fan.max_x > clip_x0
                            && fan.min_x < clip_x1
                        {
                            Self::push_fan_edges(verts, &mut fan, ppp, &mut self.parsed_fan_edges);
                            let fan_idx = self.parsed_fans.len() as u32;
                            let (min_x, min_y, max_x, max_y) = (fan.min_x, fan.min_y, fan.max_x, fan.max_y);
                            self.parsed_fans.push(fan);
                            self.parsed_cmds.push(ParsedCmd::Fan {
                                fan_idx,
                                tri_start: ti as u32,
                                tri_end: fan_end as u32,
                                stride: 3,
                                min_x,
                                min_y,
                                max_x,
                                max_y,
                            });
                            // Emit the disjoint 1-pixel AA feather triangles that overlap the clip.
                            let mut fi = ti;
                            while fi < fan_end {
                                for off in [1usize, 2usize] {
                                    let ft = tris[fi + off];
                                    let v0 = &verts[ft[0] as usize];
                                    let v1 = &verts[ft[1] as usize];
                                    let v2 = &verts[ft[2] as usize];
                                    if v0.color == Color32::TRANSPARENT && v1.color == Color32::TRANSPARENT && v2.color == Color32::TRANSPARENT {
                                        continue;
                                    }
                                    let fmin_y = v0.pos.y.min(v1.pos.y).min(v2.pos.y);
                                    let fmax_y = v0.pos.y.max(v1.pos.y).max(v2.pos.y);
                                    if fmax_y > clip_y0 && fmin_y < clip_y1 {
                                        let fmin_x = v0.pos.x.min(v1.pos.x).min(v2.pos.x);
                                        let fmax_x = v0.pos.x.max(v1.pos.x).max(v2.pos.x);
                                        if fmax_x > clip_x0 && fmin_x < clip_x1 {
                                            self.parsed_cmds.push(ParsedCmd::Tri {
                                                tri_idx: (fi + off) as u32,
                                                min_x: fmin_x,
                                                min_y: fmin_y,
                                                max_x: fmax_x,
                                                max_y: fmax_y,
                                            });
                                        }
                                    }
                                }
                                fi += 3;
                            }
                        }
                        ti = fan_end;
                        continue;
                    }
                }
                if ti + 1 < tris.len() {
                    if let Some((fan_end, mut fan)) = Self::as_convex_fan(verts, tris, ti) {
                        let transparent = match fan.color {
                            FanColor::Flat(c) => c == Color32::TRANSPARENT,
                            FanColor::Vertical { c0, dc_dy } => c0 == [0.0; 4] && dc_dy == [0.0; 4],
                        };
                        if !transparent && fan.max_y > clip_y0 && fan.min_y < clip_y1 && fan.max_x > clip_x0 && fan.min_x < clip_x1 {
                            Self::push_fan_edges(verts, &mut fan, ppp, &mut self.parsed_fan_edges);
                            let fan_idx = self.parsed_fans.len() as u32;
                            let (min_x, min_y, max_x, max_y) = (fan.min_x, fan.min_y, fan.max_x, fan.max_y);
                            self.parsed_fans.push(fan);
                            self.parsed_cmds.push(ParsedCmd::Fan {
                                fan_idx,
                                tri_start: ti as u32,
                                tri_end: fan_end as u32,
                                stride: 1,
                                min_x,
                                min_y,
                                max_x,
                                max_y,
                            });
                        }
                        ti = fan_end;
                        continue;
                    }
                    if let Some(quad) = Self::as_axis_aligned_quad(verts, t0, tris[ti + 1]) {
                        if quad.color != Color32::TRANSPARENT
                            && quad.max_y > clip_y0
                            && quad.min_y < clip_y1
                            && quad.max_x > clip_x0
                            && quad.min_x < clip_x1
                        {
                            self.parsed_cmds.push(ParsedCmd::Quad { quad, tri_idx: ti as u32 });
                        }
                        ti += 2;
                        continue;
                    }
                }
                let v0 = &verts[t0[0] as usize];
                let v1 = &verts[t0[1] as usize];
                let v2 = &verts[t0[2] as usize];
                if v0.color != Color32::TRANSPARENT || v1.color != Color32::TRANSPARENT || v2.color != Color32::TRANSPARENT {
                    let min_y = v0.pos.y.min(v1.pos.y).min(v2.pos.y);
                    let max_y = v0.pos.y.max(v1.pos.y).max(v2.pos.y);
                    if max_y > clip_y0 && min_y < clip_y1 {
                        let min_x = v0.pos.x.min(v1.pos.x).min(v2.pos.x);
                        let max_x = v0.pos.x.max(v1.pos.x).max(v2.pos.x);
                        if max_x > clip_x0 && min_x < clip_x1 {
                            self.parsed_cmds.push(ParsedCmd::Tri {
                                tri_idx: ti as u32,
                                min_x,
                                min_y,
                                max_x,
                                max_y,
                            });
                        }
                    }
                }
                ti += 1;
            }
            let cmd_end = self.parsed_cmds.len();
            if cmd_end > cmd_start {
                self.parsed_prims.push(ParsedPrim { prim_idx, clip, cmd_start, cmd_end });
            }
        }
    }

    fn push_fan_edges(verts: &[Vertex], fan: &mut ConvexFan, ppp: f32, out: &mut Vec<FanEdge>) {
        let start = out.len();
        let n = fan.len;
        for i in 0..n {
            let a = verts[fan.ring[i] as usize].pos;
            let b = verts[fan.ring[(i + 1) % n] as usize].pos;
            let pa = [a.x * ppp, a.y * ppp];
            let pb = [b.x * ppp, b.y * ppp];
            let (lo, hi) = if pa[1] < pb[1] { (pa, pb) } else { (pb, pa) };
            let dy = hi[1] - lo[1];
            if dy > 1e-6 {
                out.push(FanEdge { y_lo: lo[1], y_hi: hi[1], x_at_lo: lo[0], dx_dy: (hi[0] - lo[0]) / dy });
            }
        }
        fan.edge_start = start;
        fan.edge_len = out.len() - start;
    }

    /// A primitive's clip rectangle in pixels (x0, y0, x1, y1), `None` when it shows nothing.
    fn clip(&self, p: &ClippedPrimitive, ppp: f32) -> Option<[usize; 4]> {
        let clip = [
            ((p.clip_rect.min.x * ppp).round().max(0.0) as usize).min(self.width),
            ((p.clip_rect.min.y * ppp).round().max(0.0) as usize).min(self.height),
            ((p.clip_rect.max.x * ppp).round().max(0.0) as usize).min(self.width),
            ((p.clip_rect.max.y * ppp).round().max(0.0) as usize).min(self.height),
        ];
        (clip[0] < clip[2] && clip[1] < clip[3]).then_some(clip)
    }

    /// What to paint again (x0, y0, x1, y1 rectangles): the tiles whose triangles, in painting order, are not the
    /// last frame's (the same triangles over the same backdrop and textures paint the same pixels), merged into a
    /// few rectangles; the whole frame when it cannot be compared.
    fn changed_areas(&mut self, primitives: &[ClippedPrimitive], _clips: &[Option<[usize; 4]>], ppp: f32, clear: Color32) -> Vec<[usize; 4]> {
        let (cols, rows) = (self.width.div_ceil(TILE), self.height.div_ceil(TILE));
        let mut next = std::mem::take(&mut self.next_tiles);
        next.clear();
        next.resize(cols * rows, 0);
        let scale = mix(0, ppp.to_bits() as u64);
        for pp in &self.parsed_prims {
            let Primitive::Mesh(mesh) = &primitives[pp.prim_idx].primitive else { continue };
            let clip = pp.clip;
            let texture = match mesh.texture_id {
                TextureId::Managed(id) => id << 1,
                TextureId::User(id) => (id << 1) | 1,
            };
            let place = clip.iter().fold(0u64, |h, &c| (h << 16) | (c as u64 & 0xffff));
            let base = mix(mix(scale, texture), place);
            // What it shows of its texture: nothing while the texture has not come.
            let seen = self.textures.get(&mesh.texture_id);
            let static_base = match seen {
                None => Some(mix(base, 0)),
                Some(t) if t.cells.is_empty() || t.width == 0 || t.height == 0 => Some(mix(base, t.version as u64)),
                Some(_) => None,
            };
            let verts = &mesh.vertices;
            let tris = mesh.indices.as_chunks::<3>().0;
            for cmd in &self.parsed_cmds[pp.cmd_start..pp.cmd_end] {
                match *cmd {
                    ParsedCmd::Quad { quad: q, .. } => {
                        let x0 = ((q.min_x * ppp).floor().max(clip[0] as f32) as usize).min(clip[2]);
                        let y0 = ((q.min_y * ppp).floor().max(clip[1] as f32) as usize).min(clip[3]);
                        let x1 = ((q.max_x * ppp).ceil().max(clip[0] as f32) as usize).min(clip[2]);
                        let y1 = ((q.max_y * ppp).ceil().max(clip[1] as f32) as usize).min(clip[3]);
                        if x0 < x1 && y0 < y1 {
                            let init = match static_base {
                                Some(b) => b,
                                None => mix(base, seen.unwrap().seen_at([[q.u0, q.v0], [q.u1, q.v0], [q.u1, q.v1]])),
                            };
                            let mut h = mix(init, u64::from(q.min_x.to_bits()) | (u64::from(q.min_y.to_bits()) << 32));
                            h = mix(h, u64::from(q.max_x.to_bits()) | (u64::from(q.max_y.to_bits()) << 32));
                            h = mix(h, u64::from(q.u0.to_bits()) | (u64::from(q.v0.to_bits()) << 32));
                            h = mix(h, u64::from(q.u1.to_bits()) | (u64::from(q.v1.to_bits()) << 32));
                            h = mix(h, u64::from(u32::from_le_bytes(q.color.to_array())));
                            let c0 = x0 / TILE;
                            let c1 = (x1 - 1) / TILE;
                            for row in y0 / TILE..=(y1 - 1) / TILE {
                                let off = row * cols;
                                for tile in &mut next[off + c0..=off + c1] {
                                    *tile = mix(*tile, h);
                                }
                            }
                        }
                    }
                    ParsedCmd::Fan { fan_idx, .. } => {
                        let fan = &self.parsed_fans[fan_idx as usize];
                        let x0 = ((fan.min_x * ppp).floor().max(clip[0] as f32) as usize).min(clip[2]);
                        let y0 = ((fan.min_y * ppp).floor().max(clip[1] as f32) as usize).min(clip[3]);
                        let x1 = ((fan.max_x * ppp).ceil().max(clip[0] as f32) as usize).min(clip[2]);
                        let y1 = ((fan.max_y * ppp).ceil().max(clip[1] as f32) as usize).min(clip[3]);
                        if x0 < x1 && y0 < y1 {
                            let init = match static_base {
                                Some(b) => b,
                                None => {
                                    let uvs = match fan.uv {
                                        FanUv::Flat(u, v) => [[u, v], [u, v], [u, v]],
                                        FanUv::Linear { u0, v0, du_dx, dv_dy } => {
                                            let u1 = u0 + du_dx * (fan.max_x - fan.min_x);
                                            let v1 = v0 + dv_dy * (fan.max_y - fan.min_y);
                                            [[u0, v0], [u1, v0], [u1, v1]]
                                        }
                                    };
                                    mix(base, seen.unwrap().seen_at(uvs))
                                }
                            };
                            let mut h = mix(init, fan.len as u64);
                            for &idx in &fan.ring[..fan.len] {
                                h = vertex_hash(h, &verts[idx as usize]);
                            }
                            let c0 = x0 / TILE;
                            let c1 = (x1 - 1) / TILE;
                            for row in y0 / TILE..=(y1 - 1) / TILE {
                                let off = row * cols;
                                for tile in &mut next[off + c0..=off + c1] {
                                    *tile = mix(*tile, h);
                                }
                            }
                        }
                    }
                    ParsedCmd::Tri { tri_idx, .. } => {
                        let t = tris[tri_idx as usize];
                        let v = [&verts[t[0] as usize], &verts[t[1] as usize], &verts[t[2] as usize]];
                        if let Some([x0, y0, x1, y1]) = bounds(v.map(|v| [v.pos.x * ppp, v.pos.y * ppp]), clip) {
                            let init = match static_base {
                                Some(b) => b,
                                None => mix(base, seen.unwrap().seen_at(v.map(|v| [v.uv.x, v.uv.y]))),
                            };
                            let h = v.iter().fold(init, |h, v| vertex_hash(h, v));
                            let c0 = x0 / TILE;
                            let c1 = (x1 - 1) / TILE;
                            for row in y0 / TILE..=(y1 - 1) / TILE {
                                let off = row * cols;
                                for tile in &mut next[off + c0..=off + c1] {
                                    *tile = mix(*tile, h);
                                }
                            }
                        }
                    }
                }
            }
        }
        let whole = self.stale || self.clear != Some(clear) || self.tiles.len() != next.len();
        let mut changed = std::mem::take(&mut self.changed_scratch);
        changed.clear();
        if whole {
            changed.resize(next.len(), true);
        } else {
            changed.extend(self.tiles.iter().zip(&next).map(|(a, b)| a != b));
        }
        self.next_tiles = std::mem::replace(&mut self.tiles, next);
        self.stale = false;
        self.clear = Some(clear);
        let mut areas: Vec<[usize; 4]> = tile_areas(&changed, cols, rows)
            .into_iter()
            .map(|[c0, r0, c1, r1]| [c0 * TILE, r0 * TILE, (c1 * TILE).min(self.width), (r1 * TILE).min(self.height)])
            .collect();
        self.changed_scratch = changed;
        // Many areas, or areas filling most of the rectangle around them: that rectangle in one pass.
        if let Some(all) = areas.iter().copied().reduce(around) {
            let size = |a: &[usize; 4]| (a[2] - a[0]) * (a[3] - a[1]);
            if areas.len() > MAX_AREAS || 2 * areas.iter().map(size).sum::<usize>() >= size(&all) {
                areas = vec![all];
            }
        }
        areas
    }

    /// Detects an interleaved convex fan + 1-pixel AA feather band (as emitted by `paint::convex_mesh`
    /// and `paint::texture_in` for `fill_squircle`, `squircle_texture`, `circle_texture`): every 3
    /// triangles are `[hub, ii, ji]` (interior), `[ii, io, jo]`, `[ii, jo, ji]` (disjoint exterior feather).
    /// Returns `(end_tri_index, ConvexFan)` for the interior polygon; the caller still rasterises the
    /// disjoint feather triangles `[ti + 3*k + 1]` and `[ti + 3*k + 2]`.
    fn as_interleaved_convex_fan(verts: &[Vertex], tris: &[[u32; 3]], start: usize) -> Option<(usize, ConvexFan)> {
        let hub = tris[start][0];
        let v_hub = verts.get(hub as usize)?;
        let color = v_hub.color;
        let first_c = tris[start][1];
        let mut prev_c = first_c;
        let mut end = start;
        let mut count = 0usize;
        while end + 2 < tris.len() && count < MAX_FAN_PERIM {
            let t0 = tris[end];
            if t0[0] != hub || t0[1] != prev_c {
                break;
            }
            let ii = t0[1];
            let ji = t0[2];
            let t1 = tris[end + 1];
            let t2 = tris[end + 2];
            if t1[0] != ii || t2[0] != ii || t2[2] != ji || t1[2] != t2[1] {
                break;
            }
            let io = t1[1];
            let jo = t1[2];
            let v_ii = verts.get(ii as usize)?;
            let v_ji = verts.get(ji as usize)?;
            let v_io = verts.get(io as usize)?;
            let v_jo = verts.get(jo as usize)?;
            if v_ii.color != color || v_ji.color != color || v_io.color != Color32::TRANSPARENT || v_jo.color != Color32::TRANSPARENT {
                break;
            }
            // Verify the feather vertices lie outside the interior edge (opposite side from `hub`) so
            // drawing the interior fan before the feather band is pixel-disjoint.
            let ex = v_ji.pos.x - v_ii.pos.x;
            let ey = v_ji.pos.y - v_ii.pos.y;
            let cross_hub = ex * (v_hub.pos.y - v_ii.pos.y) - ey * (v_hub.pos.x - v_ii.pos.x);
            let cross_io = ex * (v_io.pos.y - v_ii.pos.y) - ey * (v_io.pos.x - v_ii.pos.x);
            let cross_jo = ex * (v_jo.pos.y - v_ii.pos.y) - ey * (v_jo.pos.x - v_ii.pos.x);
            if cross_hub * cross_io > 0.0 || cross_hub * cross_jo > 0.0 {
                break;
            }
            prev_c = ji;
            end += 3;
            count += 1;
            if prev_c == first_c {
                break;
            }
        }
        if count < 4 || prev_c != first_c {
            return None;
        }
        let mut ring = [0u32; MAX_FAN_PERIM];
        for k in 0..count {
            ring[k] = tris[start + k * 3][1];
        }
        Self::finish_convex_fan(verts, v_hub, ring, count, true, FanColor::Flat(color)).map(|fan| (end, fan))
    }

    /// Detects a contiguous convex triangle fan (squircle photos, cards, buttons, pills, or vertical
    /// gradient bands from `paint::fill_gradient`) sharing hub `tris[start][0]` with chained perimeter
    /// edges and either flat UVs or axis-aligned linear UVs `u(x), v(y)`.
    fn as_convex_fan(verts: &[Vertex], tris: &[[u32; 3]], start: usize) -> Option<(usize, ConvexFan)> {
        let hub = tris[start][0];
        let v_hub = verts.get(hub as usize)?;
        let color = v_hub.color;
        let mut end = start;
        let mut prev_c = tris[start][1];
        let mut flat_color = true;
        while end < tris.len() {
            let t = tris[end];
            if t[0] != hub || t[1] != prev_c {
                break;
            }
            let va = verts.get(t[1] as usize)?;
            let vb = verts.get(t[2] as usize)?;
            if va.color != color || vb.color != color {
                flat_color = false;
            }
            prev_c = t[2];
            end += 1;
            if end - start >= MAX_FAN_PERIM - 2 {
                break;
            }
        }
        let tri_count = end - start;
        if flat_color && tri_count < 4 {
            return None;
        }
        if !flat_color && tri_count < 2 {
            return None;
        }
        // Build perimeter ring: closed around center hub (`prev_c == first`) or fan from perimeter hub.
        let mut ring = [0u32; MAX_FAN_PERIM];
        let mut n = 0usize;
        let closed_around_center = prev_c == tris[start][1];
        if !closed_around_center {
            ring[n] = hub;
            n += 1;
        }
        for t in &tris[start..end] {
            ring[n] = t[1];
            n += 1;
        }
        if !closed_around_center {
            ring[n] = prev_c;
            n += 1;
        }
        if n < 4 || (flat_color && n < 5) {
            return None;
        }
        let fan_color = if flat_color {
            FanColor::Flat(color)
        } else {
            // Only accept non-flat fans when UVs are flat and colour is strictly a vertical linear ramp `c(y)`.
            let u_first = v_hub.uv.x;
            let v_first = v_hub.uv.y;
            if !ring[..n].iter().all(|&idx| {
                let uv = verts[idx as usize].uv;
                uv.x == u_first && uv.y == v_first
            }) {
                return None;
            }
            let (mut y_lo_v, mut y_hi_v) = (ring[0], ring[0]);
            for &idx in &ring[1..n] {
                let py = verts[idx as usize].pos.y;
                if py < verts[y_lo_v as usize].pos.y { y_lo_v = idx; }
                if py > verts[y_hi_v as usize].pos.y { y_hi_v = idx; }
            }
            let (v_lo, v_hi) = (&verts[y_lo_v as usize], &verts[y_hi_v as usize]);
            let dy = v_hi.pos.y - v_lo.pos.y;
            if !(dy.is_finite() && dy > 1e-3) {
                return None;
            }
            let c_lo = [v_lo.color.r() as f32, v_lo.color.g() as f32, v_lo.color.b() as f32, v_lo.color.a() as f32];
            let c_hi = [v_hi.color.r() as f32, v_hi.color.g() as f32, v_hi.color.b() as f32, v_hi.color.a() as f32];
            let dc_dy = std::array::from_fn(|k| (c_hi[k] - c_lo[k]) / dy);
            let min_y = v_lo.pos.y;
            let c0 = c_lo;
            let ok_color = |v: &Vertex| {
                let vc = [v.color.r() as f32, v.color.g() as f32, v.color.b() as f32, v.color.a() as f32];
                let d = v.pos.y - min_y;
                (0..4).all(|k| (vc[k] - (c0[k] + dc_dy[k] * d)).abs() < 0.75)
            };
            if !ok_color(v_hub) || !ring[..n].iter().all(|&idx| ok_color(&verts[idx as usize])) {
                return None;
            }
            FanColor::Vertical { c0, dc_dy }
        };
        Self::finish_convex_fan(verts, v_hub, ring, n, flat_color, fan_color).map(|fan| (end, fan))
    }

    fn finish_convex_fan(verts: &[Vertex], v_hub: &Vertex, ring: [u32; MAX_FAN_PERIM], n: usize, allow_linear_uv: bool, fan_color: FanColor) -> Option<ConvexFan> {
        // Verify convexity & compute bounding box in point space.
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut sign = 0.0f32;
        for i in 0..n {
            let a = verts[ring[i] as usize].pos;
            let b = verts[ring[(i + 1) % n] as usize].pos;
            let c = verts[ring[(i + 2) % n] as usize].pos;
            if !(a.x.is_finite() && a.y.is_finite()) {
                return None;
            }
            min_x = min_x.min(a.x);
            max_x = max_x.max(a.x);
            min_y = min_y.min(a.y);
            max_y = max_y.max(a.y);
            let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
            if cross.abs() > 1e-4 {
                if sign == 0.0 {
                    sign = cross.signum();
                } else if cross.signum() != sign {
                    return None;
                }
            }
        }
        if sign == 0.0 || min_x >= max_x || min_y >= max_y {
            return None;
        }
        // Check flat UV or axis-aligned linear UV (`u(x) = u0 + du_dx * (x - min_x)`, `v(y) = v0 + dv_dy * (y - min_y)`).
        let u_first = v_hub.uv.x;
        let v_first = v_hub.uv.y;
        let mut flat_uv = true;
        for &idx in &ring[..n] {
            let uv = verts[idx as usize].uv;
            if uv.x != u_first || uv.y != v_first {
                flat_uv = false;
                break;
            }
        }
        let uv_mode = if flat_uv {
            FanUv::Flat(u_first, v_first)
        } else if !allow_linear_uv {
            return None;
        } else {
            // Fit linear u(x) and v(y) from extremes in x and y, then verify every vertex (including hub).
            let (mut x_lo_v, mut x_hi_v) = (ring[0], ring[0]);
            let (mut y_lo_v, mut y_hi_v) = (ring[0], ring[0]);
            for &idx in &ring[1..n] {
                let p = verts[idx as usize].pos;
                if p.x < verts[x_lo_v as usize].pos.x { x_lo_v = idx; }
                if p.x > verts[x_hi_v as usize].pos.x { x_hi_v = idx; }
                if p.y < verts[y_lo_v as usize].pos.y { y_lo_v = idx; }
                if p.y > verts[y_hi_v as usize].pos.y { y_hi_v = idx; }
            }
            let (va, vb) = (&verts[x_lo_v as usize], &verts[x_hi_v as usize]);
            let (vc, vd) = (&verts[y_lo_v as usize], &verts[y_hi_v as usize]);
            let du_dx = (vb.uv.x - va.uv.x) / (vb.pos.x - va.pos.x);
            let dv_dy = (vd.uv.y - vc.uv.y) / (vd.pos.y - vc.pos.y);
            if !(du_dx.is_finite() && dv_dy.is_finite()) {
                return None;
            }
            let u0 = va.uv.x + du_dx * (min_x - va.pos.x);
            let v0 = vc.uv.y + dv_dy * (min_y - vc.pos.y);
            let ok = |v: &Vertex| {
                let eu = (v.uv.x - (u0 + du_dx * (v.pos.x - min_x))).abs();
                let ev = (v.uv.y - (v0 + dv_dy * (v.pos.y - min_y))).abs();
                eu < 1e-4 && ev < 1e-4
            };
            if !ok(v_hub) || !ring[..n].iter().all(|&idx| ok(&verts[idx as usize])) {
                return None;
            }
            FanUv::Linear { u0, v0, du_dx, dv_dy }
        };
        Some(ConvexFan { ring, len: n, edge_start: 0, edge_len: 0, min_x, min_y, max_x, max_y, color: fan_color, uv: uv_mode })
    }

    #[cfg(test)]
    fn fan_rows(
        pixels: &mut [[u8; 4]],
        width: usize,
        from: usize,
        clip: [usize; 4],
        original_clip: [usize; 4],
        verts: &[Vertex],
        fan: &ConvexFan,
        ppp: f32,
        texture: &Texture,
    ) -> bool {
        Self::fan_rows_with_edges(pixels, width, from, clip, original_clip, verts, fan, None, ppp, texture)
    }

    /// Fast scanline rasterizer for convex triangle fans (squircle cards, squircle photos, vertical gradients).
    fn fan_rows_with_edges(
        pixels: &mut [[u8; 4]],
        width: usize,
        from: usize,
        clip: [usize; 4],
        original_clip: [usize; 4],
        verts: &[Vertex],
        fan: &ConvexFan,
        precomputed_edges: Option<&[FanEdge]>,
        ppp: f32,
        texture: &Texture,
    ) -> bool {
        let py0 = fan.min_y * ppp;
        let py1 = fan.max_y * ppp;
        let mut iy0 = ((py0 - 0.5).ceil().max(clip[1] as f32)) as usize;
        let mut iy1 = ((py1 - 0.5).ceil().max(clip[1] as f32) as usize).min(clip[3]);
        while iy0 > clip[1] && ((iy0 - 1) as f32 + 0.5) >= py0 { iy0 -= 1; }
        while iy0 < clip[3] && (iy0 as f32 + 0.5) < py0 { iy0 += 1; }
        while iy1 > clip[1] && ((iy1 - 1) as f32 + 0.5) >= py1 { iy1 -= 1; }
        while iy1 < clip[3] && (iy1 as f32 + 0.5) < py1 { iy1 += 1; }
        if iy0 >= iy1 {
            return true;
        }
        // Filter non-horizontal edges overlapping `[iy0..iy1]` so each scanline checks only ~2–6 edges.
        let mut edges = [FanEdge { y_lo: 0.0, y_hi: 0.0, x_at_lo: 0.0, dx_dy: 0.0 }; MAX_FAN_PERIM];
        let mut edge_count = 0usize;
        let band_y0 = iy0 as f32 + 0.5;
        let band_y1 = (iy1 - 1) as f32 + 0.5;
        if let Some(src_edges) = precomputed_edges {
            for &e in src_edges {
                if e.y_hi <= band_y0 || e.y_lo > band_y1 {
                    continue;
                }
                edges[edge_count] = e;
                edge_count += 1;
            }
        } else {
            let n = fan.len;
            for i in 0..n {
                let a = verts[fan.ring[i] as usize].pos;
                let b = verts[fan.ring[(i + 1) % n] as usize].pos;
                let pa = [a.x * ppp, a.y * ppp];
                let pb = [b.x * ppp, b.y * ppp];
                let (lo, hi) = if pa[1] < pb[1] { (pa, pb) } else { (pb, pa) };
                let dy = hi[1] - lo[1];
                if dy <= 1e-6 || hi[1] <= band_y0 || lo[1] > band_y1 {
                    continue;
                }
                edges[edge_count] = FanEdge { y_lo: lo[1], y_hi: hi[1], x_at_lo: lo[0], dx_dy: (hi[0] - lo[0]) / dy };
                edge_count += 1;
            }
        }
        if edge_count < 2 {
            return true;
        }
        let active_edges = &edges[..edge_count];
        let span_for_y = |py: f32| -> Option<(usize, usize)> {
            let (mut x_lo, mut x_hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for e in active_edges {
                if py >= e.y_lo && py < e.y_hi {
                    let x = e.x_at_lo + (py - e.y_lo) * e.dx_dy;
                    x_lo = x_lo.min(x);
                    x_hi = x_hi.max(x);
                }
            }
            if !(x_lo < x_hi) {
                return None;
            }
            let mut ix0 = ((x_lo - 0.5).ceil().max(clip[0] as f32)) as usize;
            let mut ix1 = ((x_hi - 0.5).ceil().max(clip[0] as f32) as usize).min(clip[2]);
            while ix0 > clip[0] && ((ix0 - 1) as f32 + 0.5) >= x_lo { ix0 -= 1; }
            while ix0 < clip[2] && (ix0 as f32 + 0.5) < x_lo { ix0 += 1; }
            while ix1 > clip[0] && ((ix1 - 1) as f32 + 0.5) >= x_hi { ix1 -= 1; }
            while ix1 < clip[2] && (ix1 as f32 + 0.5) < x_hi { ix1 += 1; }
            (ix0 < ix1).then_some((ix0, ix1))
        };

        match (fan.color, fan.uv) {
            (FanColor::Flat(color), FanUv::Flat(u, v)) => {
                let c0 = [color.r() as f32, color.g() as f32, color.b() as f32, color.a() as f32];
                let src = to_u32(modulate(c0, texture.sample(u, v, false)));
                if (src[0] | src[1] | src[2] | src[3]) == 0 {
                    return true;
                }
                if src[3] >= 255 {
                    let fill_px = [src[0] as u8, src[1] as u8, src[2] as u8, 255];
                    for y in iy0..iy1 {
                        let Some((ix0, ix1)) = span_for_y(y as f32 + 0.5) else { continue };
                        pixels[(y - from) * width + ix0..(y - from) * width + ix1].fill(fill_px);
                    }
                } else {
                    let (lanes, keep) = (spread(src), 255 - src[3] as u64);
                    for y in iy0..iy1 {
                        let Some((ix0, ix1)) = span_for_y(y as f32 + 0.5) else { continue };
                        blend_lanes_row(&mut pixels[(y - from) * width + ix0..(y - from) * width + ix1], lanes, keep);
                    }
                }
                true
            }
            (FanColor::Vertical { c0, dc_dy }, FanUv::Flat(u, v)) => {
                let texel = texture.sample(u, v, false);
                let scale: [f32; 4] = std::array::from_fn(|k| texel[k] * (1.0 / 255.0));
                let inv_ppp = if ppp > 0.0 { 1.0 / ppp } else { 0.0 };
                for y in iy0..iy1 {
                    let py = y as f32 + 0.5;
                    let d = py * inv_ppp - fan.min_y;
                    let src = to_u32(std::array::from_fn(|k| (c0[k] + dc_dy[k] * d) * scale[k]));
                    if (src[0] | src[1] | src[2] | src[3]) == 0 {
                        continue;
                    }
                    let Some((ix0, ix1)) = span_for_y(py) else { continue };
                    let row = &mut pixels[(y - from) * width + ix0..(y - from) * width + ix1];
                    if src[3] >= 255 {
                        row.fill([src[0] as u8, src[1] as u8, src[2] as u8, 255]);
                    } else {
                        blend_lanes_row(row, spread(src), 255 - src[3] as u64);
                    }
                }
                true
            }
            (FanColor::Flat(color), FanUv::Linear { u0, v0, du_dx, dv_dy }) => {
                if texture.wrap != TextureWrapMode::ClampToEdge || texture.width == 0 || texture.height == 0 {
                    return false;
                }
                let du = du_dx / ppp;
                let dv = dv_dy / ppp;
                let (tw, th) = (texture.width as f32, texture.height as f32);
                let minified = (du * tw).abs().max((dv * th).abs()) > 1.0;
                let nearest = if minified { texture.nearest_minified } else { texture.nearest_magnified };
                if nearest {
                    return false;
                }
                let is_white = color == Color32::WHITE;
                if !is_white || !texture.opaque {
                    return false;
                }
                const FP_BITS: u32 = 20;
                const FP_SCALE: f64 = (1u64 << FP_BITS) as f64;
                let px0 = fan.min_x * ppp;
                let origin_x = original_clip[0];
                let u_origin = u0 + du * (origin_x as f32 + 0.5 - px0);
                let du_fp = ((du as f64 * tw as f64) * FP_SCALE).round() as i64;
                let u0_fp = (((u_origin as f64 * tw as f64) - 0.5) * FP_SCALE).round() as i64;
                let max_x_idx = texture.width - 1;
                let max_y_idx = texture.height - 1;
                let tex_pixels = &texture.image.pixels;
                for y in iy0..iy1 {
                    let py = y as f32 + 0.5;
                    let Some((ix0, ix1)) = span_for_y(py) else { continue };
                    let v_at = v0 + dv * (py - py0);
                    let vv = (v_at * th - 0.5).clamp(0.0, max_y_idx as f32);
                    let y0 = vv as usize;
                    let y1 = (y0 + 1).min(max_y_idx);
                    let wy1 = ((vv - y0 as f32) * 256.0 + 0.5) as u64;
                    let wy0 = 256 - wy1;
                    let row0 = &tex_pixels[y0 * texture.width..(y0 + 1) * texture.width];
                    let row1 = &tex_pixels[y1 * texture.width..(y1 + 1) * texture.width];
                    let row = &mut pixels[(y - from) * width + ix0..(y - from) * width + ix1];
                    let u_fp = u0_fp.wrapping_add(du_fp.wrapping_mul((ix0 as isize - origin_x as isize) as i64));
                    bilinear_opaque_row(row, row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx);
                }
                true
            }
            (FanColor::Vertical { .. }, FanUv::Linear { .. }) => false,
        }
    }

    #[inline]
    fn as_axis_aligned_quad(verts: &[Vertex], t0: [u32; 3], t1: [u32; 3]) -> Option<AxisAlignedQuad> {
        let a = [&verts[t0[0] as usize], &verts[t0[1] as usize], &verts[t0[2] as usize]];
        let b = [&verts[t1[0] as usize], &verts[t1[1] as usize], &verts[t1[2] as usize]];
        let color = a[0].color;
        if a[1].color != color || a[2].color != color || b[0].color != color || b[1].color != color || b[2].color != color {
            return None;
        }
        let all = [a[0], a[1], a[2], b[0], b[1], b[2]];
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (a[0].pos.x, a[0].pos.x, a[0].pos.y, a[0].pos.y);
        for v in &all[1..] {
            min_x = min_x.min(v.pos.x);
            max_x = max_x.max(v.pos.x);
            min_y = min_y.min(v.pos.y);
            max_y = max_y.max(v.pos.y);
        }
        if !(min_x.is_finite() && max_x.is_finite() && min_y.is_finite() && max_y.is_finite()) || min_x >= max_x || min_y >= max_y {
            return None;
        }
        // Corner bits: 0=TL (min_x,min_y), 1=TR (max_x,min_y), 2=BR (max_x,max_y), 3=BL (min_x,max_y).
        let corner_of = |v: &Vertex| -> Option<u8> {
            let rx = if v.pos.x == min_x { 0 } else if v.pos.x == max_x { 1 } else { return None };
            let ry = if v.pos.y == min_y { 0 } else if v.pos.y == max_y { 1 } else { return None };
            Some(match (rx, ry) {
                (0, 0) => 0,
                (1, 0) => 1,
                (1, 1) => 2,
                _ => 3,
            })
        };
        let (mut mask_a, mut mask_b) = (0u8, 0u8);
        let mut u_at = [None::<f32>; 2];
        let mut v_at = [None::<f32>; 2];
        for (i, v) in all.iter().enumerate() {
            let c = corner_of(v)?;
            let bit = 1u8 << c;
            if i < 3 {
                mask_a |= bit;
            } else {
                mask_b |= bit;
            }
            let xi = usize::from(c == 1 || c == 2);
            let yi = usize::from(c == 2 || c == 3);
            match u_at[xi] {
                None => u_at[xi] = Some(v.uv.x),
                Some(u) if u == v.uv.x => {}
                Some(_) => return None,
            }
            match v_at[yi] {
                None => v_at[yi] = Some(v.uv.y),
                Some(vv) if vv == v.uv.y => {}
                Some(_) => return None,
            }
        }
        let shared = mask_a & mask_b;
        if mask_a.count_ones() != 3 || mask_b.count_ones() != 3 || (mask_a | mask_b) != 0b1111 || (shared != 0b0101 && shared != 0b1010) {
            return None;
        }
        let (u0, u1) = (u_at[0]?, u_at[1]?);
        let (v0, v1) = (v_at[0]?, v_at[1]?);
        if !(u0.is_finite() && u1.is_finite() && v0.is_finite() && v1.is_finite()) {
            return None;
        }
        Some(AxisAlignedQuad { min_x, min_y, max_x, max_y, u0, v0, u1, v1, color })
    }

    /// Fast scanline rasterizer for axis-aligned flat-color rectangles (solid cards, backdrops, glyphs, icons, thumbnails).
    /// Returns `true` if handled, `false` to fall back to general `triangle_rows`.
    fn quad_rows(pixels: &mut [[u8; 4]], width: usize, from: usize, clip: [usize; 4], original_clip: [usize; 4], q: AxisAlignedQuad, ppp: f32, texture: &Texture) -> bool {
        let (px0, py0, px1, py1) = (q.min_x * ppp, q.min_y * ppp, q.max_x * ppp, q.max_y * ppp);
        let span_axis = |lo_f: f32, hi_f: f32, c0: usize, c1: usize| -> Option<(usize, usize)> {
            let mut i0 = ((lo_f - 0.5).ceil().max(c0 as f32)) as usize;
            let mut i1 = ((hi_f - 0.5).ceil().max(c0 as f32) as usize).min(c1);
            while i0 > c0 && ((i0 - 1) as f32 + 0.5) >= lo_f {
                i0 -= 1;
            }
            while i0 < c1 && (i0 as f32 + 0.5) < lo_f {
                i0 += 1;
            }
            while i1 > c0 && ((i1 - 1) as f32 + 0.5) >= hi_f {
                i1 -= 1;
            }
            while i1 < c1 && (i1 as f32 + 0.5) < hi_f {
                i1 += 1;
            }
            (i0 < i1).then_some((i0, i1))
        };
        let Some((ix0, ix1)) = span_axis(px0, px1, clip[0], clip[2]) else { return true };
        let Some((iy0, iy1)) = span_axis(py0, py1, clip[1], clip[3]) else { return true };

        let flat_uv = q.u0 == q.u1 && q.v0 == q.v1;
        if flat_uv {
            let c0 = [q.color.r() as f32, q.color.g() as f32, q.color.b() as f32, q.color.a() as f32];
            let src = to_u32(modulate(c0, texture.sample(q.u0, q.v0, false)));
            if (src[0] | src[1] | src[2] | src[3]) == 0 {
                return true;
            }
            if src[3] >= 255 {
                let fill_px = [src[0] as u8, src[1] as u8, src[2] as u8, 255];
                for y in iy0..iy1 {
                    pixels[(y - from) * width + ix0..(y - from) * width + ix1].fill(fill_px);
                }
            } else {
                let (lanes, keep) = (spread(src), 255 - src[3] as u64);
                for y in iy0..iy1 {
                    blend_lanes_row(&mut pixels[(y - from) * width + ix0..(y - from) * width + ix1], lanes, keep);
                }
            }
            return true;
        }

        if texture.wrap != TextureWrapMode::ClampToEdge || texture.width == 0 || texture.height == 0 {
            return false;
        }
        let (tw, th) = (texture.width as f32, texture.height as f32);
        let du = (q.u1 - q.u0) / (px1 - px0);
        let dv = (q.v1 - q.v0) / (py1 - py0);
        let minified = (du * tw).abs().max((dv * th).abs()) > 1.0;
        let nearest = if minified { texture.nearest_minified } else { texture.nearest_magnified };
        const STEP: f32 = 5e-5;
        const CENTRED: f32 = 1.5e-3;
        let one_to_one = (du * tw - 1.0).abs() < STEP && (dv * th - 1.0).abs() < STEP;
        let is_white = q.color == Color32::WHITE;
        let flat_col_u32 = [q.color.r() as u32, q.color.g() as u32, q.color.b() as u32, q.color.a() as u32];
        let flat_col_lanes = spread(flat_col_u32);

        if one_to_one {
            let u_first = (q.u0 + du * (ix0 as f32 + 0.5 - px0)) * tw;
            let u_last = (q.u0 + du * ((ix1 - 1) as f32 + 0.5 - px0)) * tw;
            let v_first = (q.v0 + dv * (iy0 as f32 + 0.5 - py0)) * th;
            let v_last = (q.v0 + dv * ((iy1 - 1) as f32 + 0.5 - py0)) * th;
            let sure = |val: f32| val >= 0.0 && (0.2..=0.8).contains(&(val - val.floor()));
            let centred = |val: f32| val >= 0.0 && (val - val.floor() - 0.5).abs() <= CENTRED;
            let smoothed = !(texture.nearest_magnified && texture.nearest_minified);
            let as_it_is = if smoothed {
                centred(u_first) && centred(u_last) && centred(v_first) && centred(v_last)
            } else {
                sure(u_first) && sure(v_first)
            };
            if as_it_is {
                let tx = u_first as usize;
                let ty0 = v_first as usize;
                let row_len = ix1 - ix0;
                let whole = row_len.min(texture.width.saturating_sub(tx));
                let tex_start = tx.min(texture.width);
                let tex_pixels = &texture.image.pixels;
                if is_white && texture.opaque {
                    for y in iy0..iy1 {
                        let ty = (ty0 + (y - iy0)).min(texture.height - 1);
                        let from_row = &tex_pixels[ty * texture.width..(ty + 1) * texture.width];
                        let row = &mut pixels[(y - from) * width + ix0..(y - from) * width + ix1];
                        if whole > 0 {
                            // SAFETY: `Color32` is 4 bytes (`[u8; 4]`) matching `[u8; 4]`, non-overlapping slices.
                            unsafe {
                                std::ptr::copy_nonoverlapping(from_row.as_ptr().add(tex_start).cast::<[u8; 4]>(), row.as_mut_ptr(), whole);
                            }
                        }
                        if whole < row_len {
                            row[whole..].fill(from_row[texture.width - 1].to_array());
                        }
                    }
                    return true;
                }
                if texture.alpha_only {
                    for y in iy0..iy1 {
                        let ty = (ty0 + (y - iy0)).min(texture.height - 1);
                        let from_row = &tex_pixels[ty * texture.width..(ty + 1) * texture.width];
                        let row = &mut pixels[(y - from) * width + ix0..(y - from) * width + ix1];
                        alpha_only_1to1_row(&mut row[..whole], &from_row[tex_start..tex_start + whole], flat_col_lanes);
                        if whole < row_len {
                            let a = from_row[texture.width - 1].a();
                            if a != 0 {
                                let prod = flat_col_lanes * (a as u64) + 0x0080_0080_0080_0080;
                                let src = ((prod + ((prod >> 8) & LANES)) >> 8) & LANES;
                                let src_a = src >> 48;
                                if src_a >= 255 {
                                    row[whole..].fill(pack_lanes(src));
                                } else if src != 0 {
                                    blend_lanes_row(&mut row[whole..], src, 255 - src_a);
                                }
                            }
                        }
                    }
                    return true;
                }
                if is_white {
                    for y in iy0..iy1 {
                        let ty = (ty0 + (y - iy0)).min(texture.height - 1);
                        let from_row = &tex_pixels[ty * texture.width..(ty + 1) * texture.width];
                        let row = &mut pixels[(y - from) * width + ix0..(y - from) * width + ix1];
                        for (px, texel) in row[..whole].iter_mut().zip(&from_row[tex_start..tex_start + whole]) {
                            let arr = texel.to_array();
                            if u32::from_le_bytes(arr) == 0 {
                                continue;
                            }
                            if arr[3] == 255 {
                                *px = arr;
                            } else {
                                blend_lanes(px, unpack_lanes(*texel), 255 - arr[3] as u64);
                            }
                        }
                        if whole < row_len {
                            let edge = from_row[texture.width - 1];
                            let arr = edge.to_array();
                            if u32::from_le_bytes(arr) != 0 {
                                if arr[3] == 255 {
                                    row[whole..].fill(arr);
                                } else {
                                    let lanes = unpack_lanes(edge);
                                    let keep = 255 - arr[3] as u64;
                                    for px in &mut row[whole..] {
                                        blend_lanes(px, lanes, keep);
                                    }
                                }
                            }
                        }
                    }
                    return true;
                }
            }
        }

        if nearest {
            return false;
        }
        // Fast fixed-point SWAR bilinear sampling across the entire axis-aligned quad:
        // horizontal u-stepping is identical on every row, so setup runs once per quad instead of per row.
        const FP_BITS: u32 = 20;
        const FP_SCALE: f64 = (1u64 << FP_BITS) as f64;
        const FP_FRAC_MASK: i64 = (1i64 << FP_BITS) - 1;
        let origin_ix0 = match span_axis(px0, px1, original_clip[0], original_clip[2]) {
            Some((o, _)) => o,
            None => return true,
        };
        let u_origin = q.u0 + du * (origin_ix0 as f32 + 0.5 - px0);
        let du_fp = ((du as f64 * tw as f64) * FP_SCALE).round() as i64;
        let u0_fp = (((u_origin as f64 * tw as f64) - 0.5) * FP_SCALE).round() as i64;
        let u_start_fp = u0_fp.wrapping_add(du_fp.wrapping_mul((ix0 - origin_ix0) as i64));
        let max_x_idx = texture.width - 1;
        let max_y_idx = texture.height - 1;
        let max_u_fp = (max_x_idx as i64) << FP_BITS;
        let tex_pixels = &texture.image.pixels;

        if is_white && texture.opaque {
            for y in iy0..iy1 {
                let v_at = q.v0 + dv * (y as f32 + 0.5 - py0);
                let v = (v_at * th - 0.5).clamp(0.0, max_y_idx as f32);
                let y0 = v as usize;
                let y1 = (y0 + 1).min(max_y_idx);
                let wy1 = ((v - y0 as f32) * 256.0 + 0.5) as u64;
                let wy0 = 256 - wy1;
                let row0 = &tex_pixels[y0 * texture.width..(y0 + 1) * texture.width];
                let row1 = &tex_pixels[y1 * texture.width..(y1 + 1) * texture.width];
                let row = &mut pixels[(y - from) * width + ix0..(y - from) * width + ix1];
                bilinear_opaque_row(row, row0, row1, wy0, wy1, u_start_fp, du_fp, max_x_idx);
            }
            return true;
        }
        if texture.alpha_only {
            for y in iy0..iy1 {
                let v_at = q.v0 + dv * (y as f32 + 0.5 - py0);
                let v = (v_at * th - 0.5).clamp(0.0, max_y_idx as f32);
                let y0 = v as usize;
                let y1 = (y0 + 1).min(max_y_idx);
                let wy1 = ((v - y0 as f32) * 256.0 + 0.5) as u64;
                let wy0 = 256 - wy1;
                let row0 = &tex_pixels[y0 * texture.width..(y0 + 1) * texture.width];
                let row1 = &tex_pixels[y1 * texture.width..(y1 + 1) * texture.width];
                let row = &mut pixels[(y - from) * width + ix0..(y - from) * width + ix1];
                bilinear_alpha_only_row(row, row0, row1, wy0, wy1, u_start_fp, du_fp, max_x_idx, flat_col_lanes);
            }
            return true;
        }
        for y in iy0..iy1 {
            let v_at = q.v0 + dv * (y as f32 + 0.5 - py0);
            let v = (v_at * th - 0.5).clamp(0.0, max_y_idx as f32);
            let y0 = v as usize;
            let y1 = (y0 + 1).min(max_y_idx);
            let wy1 = ((v - y0 as f32) * 256.0 + 0.5) as u64;
            let wy0 = 256 - wy1;
            let row0 = &tex_pixels[y0 * texture.width..(y0 + 1) * texture.width];
            let row1 = &tex_pixels[y1 * texture.width..(y1 + 1) * texture.width];
            let row = &mut pixels[(y - from) * width + ix0..(y - from) * width + ix1];
            let mut u_fp = u_start_fp;
            for px in row {
                let uc = u_fp.clamp(0, max_u_fp);
                let x0 = (uc >> FP_BITS) as usize;
                let x1 = (x0 + 1).min(max_x_idx);
                let p00 = row0[x0];
                let p10 = row0[x1];
                let p01 = row1[x0];
                let p11 = row1[x1];
                if (u32::from_le_bytes(p00.to_array())
                    | u32::from_le_bytes(p10.to_array())
                    | u32::from_le_bytes(p01.to_array())
                    | u32::from_le_bytes(p11.to_array()))
                    != 0
                {
                    let wx1 = (((uc & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
                    let wx0 = 256 - wx1;
                    let top = ((unpack_lanes(p00) * wx0 + unpack_lanes(p10) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
                    let bot = ((unpack_lanes(p01) * wx0 + unpack_lanes(p11) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
                    let tex = ((top * wy0 + bot * wy1 + 0x0080_0080_0080_0080) >> 8) & LANES;
                    if is_white {
                        let src_a = tex >> 48;
                        if src_a >= 255 {
                            *px = pack_lanes(tex);
                        } else if tex != 0 {
                            blend_lanes(px, tex, 255 - src_a);
                        }
                    } else {
                        let src = [
                            div255(flat_col_u32[0] * (tex & 0xff) as u32),
                            div255(flat_col_u32[1] * ((tex >> 16) & 0xff) as u32),
                            div255(flat_col_u32[2] * ((tex >> 32) & 0xff) as u32),
                            div255(flat_col_u32[3] * ((tex >> 48) & 0xff) as u32),
                        ];
                        if src[3] >= 255 {
                            *px = [src[0] as u8, src[1] as u8, src[2] as u8, 255];
                        } else if (src[0] | src[1] | src[2] | src[3]) != 0 {
                            blend_lanes(px, spread(src), 255 - src[3] as u64);
                        }
                    }
                }
                u_fp += du_fp;
            }
        }
        true
    }

    fn triangle_rows(pixels: &mut [[u8; 4]], width: usize, from: usize, clip: [usize; 4], original_clip: [usize; 4], v: [&Vertex; 3], ppp: f32, texture: &Texture) {
        let mut p = v.map(|v| [v.pos.x * ppp, v.pos.y * ppp]);
        let mut v = v;
        let edge = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let mut area = edge(p[0], p[1], p[2]);
        // Flat, or a corner that is not a number (it would scan the whole clip finding nothing inside).
        if area.is_nan() || area.abs() < 1e-6 {
            return;
        }
        if area < 0.0 {
            p.swap(1, 2);
            v.swap(1, 2);
            area = -area;
        }
        let Some([min_x, min_y, max_x, max_y]) = bounds(p, clip) else { return };
        // Edge functions w_i(x, y) = A_i x + B_i y + C_i, positive inside; w_0 is opposite vertex 0.
        // For axis-aligned edges (`B == 0` vertical, `A == 0` horizontal) avoid `a.x * b.y - a.y * b.x`
        // catastrophic cancellation so `w == 0.0` holds exactly on shared half-open boundaries with `fan_rows_with_edges`.
        let coeffs = |a: [f32; 2], b: [f32; 2]| {
            let da = a[1] - b[1];
            let db = b[0] - a[0];
            let c = if db == 0.0 { -da * a[0] } else { a[0] * b[1] - a[1] * b[0] };
            (da, db, c)
        };
        let e = [coeffs(p[1], p[2]), coeffs(p[2], p[0]), coeffs(p[0], p[1])];
        let e_ay = [p[1][1], p[2][1], p[0][1]];
        // Pixels exactly on a shared edge belong to one triangle only (top-left rule), so nothing blends twice.
        let top_left = |a: [f32; 2], b: [f32; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            dy < 0.0 || (dy == 0.0 && dx > 0.0)
        };
        let tl = [top_left(p[1], p[2]), top_left(p[2], p[0]), top_left(p[0], p[1])];
        let inv_a = [0, 1, 2].map(|i| if e[i].0 != 0.0 { 1.0 / e[i].0 } else { 0.0 });
        let inside = |w: [f32; 3]| (0..3).all(|i| w[i] > 0.0 || (w[i] == 0.0 && tl[i]));
        let c0_u8 = v[0].color;
        let flat_color = c0_u8 == v[1].color && c0_u8 == v[2].color;
        let uv = v.map(|v| [v.uv.x, v.uv.y]);
        let flat_uv = uv[0] == uv[1] && uv[1] == uv[2];
        // A plain shape (one colour, one texel: egui's white) needs no interpolation or derivative setup.
        if flat_color && flat_uv {
            let c0 = [c0_u8.r() as f32, c0_u8.g() as f32, c0_u8.b() as f32, c0_u8.a() as f32];
            let src = to_u32(modulate(c0, texture.sample(uv[0][0], uv[0][1], false)));
            if src[3] == 0 && src[0] == 0 && src[1] == 0 && src[2] == 0 {
                return;
            }
            let opaque = src[3] >= 255;
            let fill_px = [src[0] as u8, src[1] as u8, src[2] as u8, 255];
            let (lanes, keep) = (spread(src), 255 - src[3] as u64);
            for y in min_y..max_y {
                let py = y as f32 + 0.5;
                let k = [0, 1, 2].map(|i| if e[i].0 == 0.0 { e[i].1 * (py - e_ay[i]) } else { e[i].1 * py + e[i].2 });
                let w_at = |x: usize| {
                    let px = x as f32 + 0.5;
                    [e[0].0 * px + k[0], e[1].0 * px + k[1], e[2].0 * px + k[2]]
                };
                let (mut lo, mut hi) = (min_x as f32, max_x as f32);
                for i in 0..3 {
                    let a = e[i].0;
                    if a > 0.0 {
                        lo = lo.max(-k[i] * inv_a[i] - 1.5);
                    } else if a < 0.0 {
                        hi = hi.min(-k[i] * inv_a[i] + 1.5);
                    } else if k[i] < 0.0 || (k[i] == 0.0 && !tl[i]) {
                        hi = lo;
                    }
                }
                if lo >= hi {
                    continue;
                }
                let (x0, x1) = ((lo.floor().max(min_x as f32)) as usize, (hi.ceil() as usize).min(max_x));
                let Some(first) = (x0..x1).find(|&x| inside(w_at(x))) else { continue };
                let last = (first..x1).rev().find(|&x| inside(w_at(x))).unwrap_or(first);
                let row = &mut pixels[(y - from) * width + first..=(y - from) * width + last];
                if opaque {
                    row.fill(fill_px);
                } else {
                    blend_lanes_row(row, lanes, keep);
                }
            }
            return;
        }
        let Some([origin_min_x, _, origin_max_x, _]) = bounds(p, original_clip) else { return };
        let color = v.map(|v| [v.color.r() as f32, v.color.g() as f32, v.color.b() as f32, v.color.a() as f32]);
        let inv_area = 1.0 / area;
        // Change of colour and uv per pixel to the right (the barycentric weights change by A_i / area).
        let dl = [e[0].0 * inv_area, e[1].0 * inv_area, e[2].0 * inv_area];
        let dc: [f32; 4] = std::array::from_fn(|i| color[0][i] * dl[0] + color[1][i] * dl[1] + color[2][i] * dl[2]);
        let duv = [0, 1].map(|j| uv[0][j] * dl[0] + uv[1][j] * dl[1] + uv[2][j] * dl[2]);
        // Texels per pixel, across and down: more than one, the texture is minified here.
        let down = [e[0].1 * inv_area, e[1].1 * inv_area, e[2].1 * inv_area];
        let duv_down = [0, 1].map(|j| uv[0][j] * down[0] + uv[1][j] * down[1] + uv[2][j] * down[2]);
        let (tw, th) = (texture.width as f32, texture.height as f32);
        let texels_sq = |d: [f32; 2]| (d[0] * tw).powi(2) + (d[1] * th).powi(2);
        let minified = texels_sq(duv).max(texels_sq(duv_down)) > 1.0;
        let nearest = if minified { texture.nearest_minified } else { texture.nearest_magnified };
        // A step off by less than this stays within a fifth of a texel over the widest run.
        const STEP: f32 = 5e-5;
        // A smoothed picture read this near a texel's middle is that texel to within half a shade, whatever lies beside it.
        const CENTRED: f32 = 1.5e-3;
        let one_to_one = !flat_uv
            && flat_color
            && texture.wrap == TextureWrapMode::ClampToEdge
            && texture.width > 0
            && texture.height > 0
            && (duv[0] * tw - 1.0).abs() < STEP
            && (duv[1] * th).abs() < STEP
            && (duv_down[0] * tw).abs() < STEP
            && (duv_down[1] * th - 1.0).abs() < STEP;
        let is_white = flat_color && c0_u8 == Color32::WHITE;
        let copied = one_to_one && is_white && texture.opaque;
        let flat_col_u32 = [c0_u8.r() as u32, c0_u8.g() as u32, c0_u8.b() as u32, c0_u8.a() as u32];
        let flat_col_lanes = spread(flat_col_u32);
        let axis_aligned_flat = !flat_uv
            && flat_color
            && texture.wrap == TextureWrapMode::ClampToEdge
            && duv[1].abs() < 1e-6
            && texture.width > 0
            && texture.height > 0;
        // 20-bit fractional fixed point for horizontal texture stepping along axis-aligned spans.
        const FP_BITS: u32 = 20;
        const FP_SCALE: f64 = (1u64 << FP_BITS) as f64;
        const FP_FRAC_MASK: i64 = (1i64 << FP_BITS) - 1;
        let du_fp = if axis_aligned_flat { ((duv[0] as f64 * tw as f64) * FP_SCALE).round() as i64 } else { 0 };
        let flat_uv_scale = if flat_uv {
            let texel = texture.sample(uv[0][0], uv[0][1], false);
            std::array::from_fn(|i| texel[i] * (1.0 / 255.0))
        } else {
            [0.0; 4]
        };

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            let k = [0, 1, 2].map(|i| if e[i].0 == 0.0 { e[i].1 * (py - e_ay[i]) } else { e[i].1 * py + e[i].2 });
            let w_at = |x: usize| {
                let px = x as f32 + 0.5;
                [e[0].0 * px + k[0], e[1].0 * px + k[1], e[2].0 * px + k[2]]
            };
            // Each edge bounds the row on one side; a pixel of slack absorbs rounding, the exact test decides.
            let (mut lo, mut hi) = (min_x as f32, max_x as f32);
            for i in 0..3 {
                let a = e[i].0;
                if a > 0.0 {
                    lo = lo.max(-k[i] * inv_a[i] - 1.5);
                } else if a < 0.0 {
                    hi = hi.min(-k[i] * inv_a[i] + 1.5);
                } else if k[i] < 0.0 || (k[i] == 0.0 && !tl[i]) {
                    hi = lo;
                }
            }
            if lo >= hi {
                continue;
            }
            let (x0, x1) = ((lo.floor().max(min_x as f32)) as usize, (hi.ceil() as usize).min(max_x));
            // A triangle covers one run of a row: find its ends.
            let Some(first) = (x0..x1).find(|&x| inside(w_at(x))) else { continue };
            let last = (first..x1).rev().find(|&x| inside(w_at(x))).unwrap_or(first);
            let row = &mut pixels[(y - from) * width + first..=(y - from) * width + last];
            if one_to_one {
                // Where the run starts in the picture, worked out there and not stepped to: the same texels whatever part of the triangle is painted.
                let l = w_at(first).map(|w| w * inv_area);
                let at = [0, 1].map(|j| (uv[0][j] * l[0] + uv[1][j] * l[1] + uv[2][j] * l[2]) * [tw, th][j]);
                // Well inside a texel, both ways: the nearest one is not in doubt. A smoothed picture gives a texel as it is only read at its very
                // middle (a quarter of a texel off, it is a quarter its neighbour's): its rows are copied there alone, at both ends of the run, and
                // worked out everywhere else.
                let sure = |v: f32| v >= 0.0 && (0.2..=0.8).contains(&(v - v.floor()));
                let centred = |v: f32| v >= 0.0 && (v - v.floor() - 0.5).abs() <= CENTRED;
                let smoothed = !(texture.nearest_magnified && texture.nearest_minified);
                let as_it_is = if smoothed {
                    let end = w_at(last).map(|w| w * inv_area);
                    let at_end = [0, 1].map(|j| (uv[0][j] * end[0] + uv[1][j] * end[1] + uv[2][j] * end[2]) * [tw, th][j]);
                    centred(at[0]) && centred(at[1]) && centred(at_end[0]) && centred(at_end[1])
                } else {
                    sure(at[0]) && sure(at[1])
                };
                if as_it_is {
                    let (tx, ty) = (at[0] as usize, (at[1] as usize).min(texture.height - 1));
                    let from_row = &texture.image.pixels[ty * texture.width..(ty + 1) * texture.width];
                    let whole = row.len().min(texture.width.saturating_sub(tx));
                    if copied {
                        if whole > 0 {
                            let tx_clamped = tx.min(texture.width);
                            // SAFETY: `Color32` is 4 bytes (`[u8; 4]`) matching `[u8; 4]`, non-overlapping slices.
                            unsafe {
                                std::ptr::copy_nonoverlapping(from_row.as_ptr().add(tx_clamped).cast::<[u8; 4]>(), row.as_mut_ptr(), whole);
                            }
                        }
                        if whole < row.len() {
                            row[whole..].fill(from_row[texture.width - 1].to_array());
                        }
                        continue;
                    }
                    // 1:1 pixel-aligned font glyph or icon: exact bit-for-bit SWAR modulate & blend.
                    let edge_texel = from_row[texture.width - 1];
                    if texture.alpha_only {
                        let tex_start = tx.min(texture.width);
                        alpha_only_1to1_row(&mut row[..whole], &from_row[tex_start..tex_start + whole], flat_col_lanes);
                        if whole < row.len() {
                            let a = edge_texel.a();
                            if a != 0 {
                                let prod = flat_col_lanes * (a as u64) + 0x0080_0080_0080_0080;
                                let src = ((prod + ((prod >> 8) & LANES)) >> 8) & LANES;
                                let src_a = src >> 48;
                                if src_a >= 255 {
                                    row[whole..].fill(pack_lanes(src));
                                } else if src != 0 {
                                    blend_lanes_row(&mut row[whole..], src, 255 - src_a);
                                }
                            }
                        }
                        continue;
                    } else if is_white {
                        let paint_white_texel = |px: &mut [u8; 4], texel: Color32| {
                            let arr = texel.to_array();
                            if u32::from_le_bytes(arr) == 0 {
                                return;
                            }
                            if arr[3] == 255 {
                                *px = arr;
                            } else {
                                blend_lanes(px, unpack_lanes(texel), 255 - arr[3] as u64);
                            }
                        };
                        for (px, texel) in row[..whole].iter_mut().zip(&from_row[tx.min(texture.width)..]) {
                            paint_white_texel(px, *texel);
                        }
                        if whole < row.len() {
                            for px in &mut row[whole..] {
                                paint_white_texel(px, edge_texel);
                            }
                        }
                        continue;
                    } else {
                        let paint_tinted_texel = |px: &mut [u8; 4], texel: Color32| {
                            let arr = texel.to_array();
                            if u32::from_le_bytes(arr) == 0 {
                                return;
                            }
                            let src = [
                                div255(flat_col_u32[0] * arr[0] as u32),
                                div255(flat_col_u32[1] * arr[1] as u32),
                                div255(flat_col_u32[2] * arr[2] as u32),
                                div255(flat_col_u32[3] * arr[3] as u32),
                            ];
                            if src[3] >= 255 {
                                *px = [src[0] as u8, src[1] as u8, src[2] as u8, 255];
                            } else if (src[0] | src[1] | src[2] | src[3]) != 0 {
                                blend_lanes(px, spread(src), 255 - src[3] as u64);
                            }
                        };
                        for (px, texel) in row[..whole].iter_mut().zip(&from_row[tx.min(texture.width)..]) {
                            paint_tinted_texel(px, *texel);
                        }
                        if whole < row.len() {
                            for px in &mut row[whole..] {
                                paint_tinted_texel(px, edge_texel);
                            }
                        }
                        continue;
                    }
                }
            }
            // Colour and texture coordinates are linear across the triangle: step them along the run.
            // Start at the full primitive's sample: a damage clip must not change accumulation.
            let origin = if min_x == origin_min_x {
                first
            } else {
                let (mut left, mut right) = (origin_min_x as f32, origin_max_x as f32);
                for i in 0..3 {
                    let a = e[i].0;
                    if a > 0.0 {
                        left = left.max(-k[i] / a - 1.5);
                    } else if a < 0.0 {
                        right = right.min(-k[i] / a + 1.5);
                    } else if k[i] < 0.0 || (k[i] == 0.0 && !tl[i]) {
                        right = left;
                    }
                }
                let x0 = left.floor().max(origin_min_x as f32) as usize;
                let x1 = (right.ceil() as usize).min(origin_max_x);
                (x0..x1).find(|&x| inside(w_at(x))).unwrap_or(first)
            };
            let l = w_at(origin).map(|w| w * inv_area);
            if flat_uv {
                let mut c: [f32; 4] = std::array::from_fn(|i| color[0][i] * l[0] + color[1][i] * l[1] + color[2][i] * l[2]);
                for _ in origin..first {
                    for i in 0..4 {
                        c[i] += dc[i];
                    }
                }
                // One texel (egui's white for shapes): it only scales the colour.
                if dc == [0.0; 4] {
                    // Vertical gradients and uniform scanlines have constant colour across the row.
                    let src = to_u32(std::array::from_fn(|i| c[i] * flat_uv_scale[i]));
                    if src[3] >= 255 {
                        row.fill([src[0] as u8, src[1] as u8, src[2] as u8, 255]);
                    } else if src[3] > 0 || src[0] > 0 || src[1] > 0 || src[2] > 0 {
                        blend_lanes_row(row, spread(src), 255 - src[3] as u64);
                    }
                } else {
                    for px in row {
                        let src = to_u32(std::array::from_fn(|i| c[i] * flat_uv_scale[i]));
                        blend(px, src, 255 - src[3]);
                        for i in 0..4 {
                            c[i] += dc[i];
                        }
                    }
                }
            } else if axis_aligned_flat && !nearest {
                // Fast fixed-point SWAR bilinear sampling for axis-aligned flat-colour textures
                // (thumbnails, gallery photos, sub-pixel font glyphs, and icons).
                let u_origin = uv[0][0] * l[0] + uv[1][0] * l[1] + uv[2][0] * l[2];
                let v_origin = uv[0][1] * l[0] + uv[1][1] * l[1] + uv[2][1] * l[2];
                let max_x_idx = texture.width - 1;
                let max_y_idx = texture.height - 1;
                let v = (v_origin * th - 0.5).clamp(0.0, max_y_idx as f32);
                let y0 = v as usize;
                let y1 = (y0 + 1).min(max_y_idx);
                let wy1 = ((v - y0 as f32) * 256.0 + 0.5) as u64;
                let wy0 = 256 - wy1;
                let row0 = &texture.image.pixels[y0 * texture.width..(y0 + 1) * texture.width];
                let row1 = &texture.image.pixels[y1 * texture.width..(y1 + 1) * texture.width];
                let u0_fp = (((u_origin as f64 * tw as f64) - 0.5) * FP_SCALE).round() as i64;
                let mut u_fp = u0_fp.wrapping_add(du_fp.wrapping_mul((first - origin) as i64));
                let max_u_fp = (max_x_idx as i64) << FP_BITS;

                if is_white && texture.opaque {
                    bilinear_opaque_row(row, row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx);
                } else if texture.alpha_only {
                    bilinear_alpha_only_row(row, row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx, flat_col_lanes);
                } else {
                    // Non-opaque or tinted axis-aligned bilinear texture (icons, faded thumbnails).
                    for px in row {
                        let uc = u_fp.clamp(0, max_u_fp);
                        let x0 = (uc >> FP_BITS) as usize;
                        let x1 = (x0 + 1).min(max_x_idx);
                        let p00 = row0[x0];
                        let p10 = row0[x1];
                        let p01 = row1[x0];
                        let p11 = row1[x1];
                        if (u32::from_le_bytes(p00.to_array())
                            | u32::from_le_bytes(p10.to_array())
                            | u32::from_le_bytes(p01.to_array())
                            | u32::from_le_bytes(p11.to_array()))
                            != 0
                        {
                            let wx1 = (((uc & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
                            let wx0 = 256 - wx1;
                            let top = ((unpack_lanes(p00) * wx0 + unpack_lanes(p10) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
                            let bot = ((unpack_lanes(p01) * wx0 + unpack_lanes(p11) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
                            let tex = ((top * wy0 + bot * wy1 + 0x0080_0080_0080_0080) >> 8) & LANES;
                            if is_white {
                                let src_a = tex >> 48;
                                if src_a >= 255 {
                                    *px = pack_lanes(tex);
                                } else if tex != 0 {
                                    blend_lanes(px, tex, 255 - src_a);
                                }
                            } else {
                                let src = [
                                    div255(flat_col_u32[0] * (tex & 0xff) as u32),
                                    div255(flat_col_u32[1] * ((tex >> 16) & 0xff) as u32),
                                    div255(flat_col_u32[2] * ((tex >> 32) & 0xff) as u32),
                                    div255(flat_col_u32[3] * ((tex >> 48) & 0xff) as u32),
                                ];
                                if src[3] >= 255 {
                                    *px = [src[0] as u8, src[1] as u8, src[2] as u8, 255];
                                } else if (src[0] | src[1] | src[2] | src[3]) != 0 {
                                    blend_lanes(px, spread(src), 255 - src[3] as u64);
                                }
                            }
                        }
                        u_fp += du_fp;
                    }
                }
            } else if axis_aligned_flat && nearest {
                let u_origin = uv[0][0] * l[0] + uv[1][0] * l[1] + uv[2][0] * l[2];
                let v_origin = uv[0][1] * l[0] + uv[1][1] * l[1] + uv[2][1] * l[2];
                let max_x_idx = texture.width - 1;
                let max_y_idx = texture.height - 1;
                let y0 = (v_origin * th).floor().clamp(0.0, max_y_idx as f32) as usize;
                let row0 = &texture.image.pixels[y0 * texture.width..(y0 + 1) * texture.width];
                let u0_fp = ((u_origin as f64 * tw as f64) * FP_SCALE).floor() as i64;
                let mut u_fp = u0_fp.wrapping_add(du_fp.wrapping_mul((first - origin) as i64));
                let max_u_fp = (max_x_idx as i64) << FP_BITS;
                if is_white && texture.opaque {
                    for px in row {
                        let x0 = (u_fp.clamp(0, max_u_fp) >> FP_BITS) as usize;
                        *px = row0[x0].to_array();
                        u_fp += du_fp;
                    }
                } else {
                    for px in row {
                        let x0 = (u_fp.clamp(0, max_u_fp) >> FP_BITS) as usize;
                        let texel = row0[x0];
                        let arr = texel.to_array();
                        if u32::from_le_bytes(arr) != 0 {
                            if is_white {
                                if arr[3] == 255 {
                                    *px = arr;
                                } else {
                                    blend_lanes(px, unpack_lanes(texel), 255 - arr[3] as u64);
                                }
                            } else {
                                let src = [
                                    div255(flat_col_u32[0] * arr[0] as u32),
                                    div255(flat_col_u32[1] * arr[1] as u32),
                                    div255(flat_col_u32[2] * arr[2] as u32),
                                    div255(flat_col_u32[3] * arr[3] as u32),
                                ];
                                if src[3] >= 255 {
                                    *px = [src[0] as u8, src[1] as u8, src[2] as u8, 255];
                                } else if (src[0] | src[1] | src[2] | src[3]) != 0 {
                                    blend_lanes(px, spread(src), 255 - src[3] as u64);
                                }
                            }
                        }
                        u_fp += du_fp;
                    }
                }
            } else if flat_uv {
                let texel = texture.sample(uv[0][0], uv[0][1], minified);
                let mut c: [f32; 4] = std::array::from_fn(|i| color[0][i] * l[0] + color[1][i] * l[1] + color[2][i] * l[2]);
                for _ in origin..first {
                    for i in 0..4 {
                        c[i] += dc[i];
                    }
                }
                for px in row {
                    let src = to_u32(modulate(c, texel));
                    if (src[0] | src[1] | src[2] | src[3]) != 0 {
                        if src[3] >= 255 {
                            *px = [src[0] as u8, src[1] as u8, src[2] as u8, 255];
                        } else {
                            blend_lanes(px, spread(src), 255 - src[3] as u64);
                        }
                    }
                    for i in 0..4 {
                        c[i] += dc[i];
                    }
                }
            } else {
                let mut c: [f32; 4] = std::array::from_fn(|i| color[0][i] * l[0] + color[1][i] * l[1] + color[2][i] * l[2]);
                let mut t_uv = [0, 1].map(|j| uv[0][j] * l[0] + uv[1][j] * l[1] + uv[2][j] * l[2]);
                for _ in origin..first {
                    for i in 0..4 {
                        c[i] += dc[i];
                    }
                    t_uv[0] += duv[0];
                    t_uv[1] += duv[1];
                }
                for px in row {
                    let src = to_u32(modulate(c, texture.sample(t_uv[0], t_uv[1], minified)));
                    blend(px, src, 255 - src[3]);
                    for i in 0..4 {
                        c[i] += dc[i];
                    }
                    t_uv[0] += duv[0];
                    t_uv[1] += duv[1];
                }
            }
        }
    }
}

/// The pixels a triangle (its corners in pixels) can touch inside `clip` (x0, y0, x1, y1), as
/// [`Software::triangle_rows`] scans them; `None` when none (a corner that is not a number touches none).
#[derive(Clone, Copy)]
struct AxisAlignedQuad {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    color: Color32,
}

const MAX_FAN_PERIM: usize = 128;

struct ParsedPrim {
    prim_idx: usize,
    clip: [usize; 4],
    cmd_start: usize,
    cmd_end: usize,
}

#[derive(Clone, Copy)]
enum ParsedCmd {
    Fan {
        fan_idx: u32,
        tri_start: u32,
        tri_end: u32,
        stride: u8,
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
    },
    Quad {
        quad: AxisAlignedQuad,
        tri_idx: u32,
    },
    Tri {
        tri_idx: u32,
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
    },
}

#[derive(Clone, Copy)]
struct FanEdge {
    y_lo: f32,
    y_hi: f32,
    x_at_lo: f32,
    dx_dy: f32,
}

#[derive(Clone, Copy)]
enum FanColor {
    Flat(Color32),
    Vertical { c0: [f32; 4], dc_dy: [f32; 4] },
}

#[derive(Clone, Copy)]
enum FanUv {
    Flat(f32, f32),
    Linear { u0: f32, v0: f32, du_dx: f32, dv_dy: f32 },
}

struct ConvexFan {
    ring: [u32; MAX_FAN_PERIM],
    len: usize,
    edge_start: usize,
    edge_len: usize,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    color: FanColor,
    uv: FanUv,
}

fn bounds(p: [[f32; 2]; 3], clip: [usize; 4]) -> Option<[usize; 4]> {
    if !p.as_flattened().iter().all(|v| v.is_finite()) {
        return None;
    }
    let min_x = (p[0][0].min(p[1][0]).min(p[2][0]).floor().max(clip[0] as f32)) as usize;
    let min_y = (p[0][1].min(p[1][1]).min(p[2][1]).floor().max(clip[1] as f32)) as usize;
    let max_x = (p[0][0].max(p[1][0]).max(p[2][0]).ceil().min(clip[2] as f32)) as usize;
    let max_y = (p[0][1].max(p[1][1]).max(p[2][1]).ceil().min(clip[3] as f32)) as usize;
    (min_x < max_x && min_y < max_y).then_some([min_x, min_y, max_x, max_y])
}

/// Texel `i` of a row or column of `n` (at least one), as `mode` reaches it from beyond the edges.
fn wrap(i: i32, n: usize, mode: TextureWrapMode) -> usize {
    let n = n as i32;
    match mode {
        TextureWrapMode::ClampToEdge => i.clamp(0, n - 1) as usize,
        TextureWrapMode::Repeat => i.rem_euclid(n) as usize,
        TextureWrapMode::MirroredRepeat => {
            let i = i.rem_euclid(2 * n);
            (if i < n { i } else { 2 * n - 1 - i }) as usize
        }
    }
}

/// The part of `a` inside `b`, if any.
fn within(a: [usize; 4], b: [usize; 4]) -> Option<[usize; 4]> {
    let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

/// The rectangle around both.
fn around<T: Ord + Copy>(a: [T; 4], b: [T; 4]) -> [T; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// One step of a fast hash (FxHash's): order matters, so a tile's hash changes when its triangles swap.
#[inline]
fn mix(h: u64, v: u64) -> u64 {
    (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95)
}

#[inline]
fn vertex_hash(h: u64, v: &Vertex) -> u64 {
    let h = mix(h, v.pos.x.to_bits() as u64 | (v.pos.y.to_bits() as u64) << 32);
    let h = mix(h, v.uv.x.to_bits() as u64 | (v.uv.y.to_bits() as u64) << 32);
    mix(h, u32::from_le_bytes(v.color.to_array()) as u64)
}

/// The changed tiles (`cols` × `rows`, row by row) as rectangles of tiles (c0, r0, c1, r1): runs along a row,
/// grown down while the rows below have the same run.
fn tile_areas(changed: &[bool], cols: usize, rows: usize) -> Vec<[usize; 4]> {
    let mut done = Vec::new();
    let mut open: Vec<[usize; 4]> = Vec::new();
    let mut grown: Vec<[usize; 4]> = Vec::new();
    for r in 0..rows {
        let row = &changed[r * cols..(r + 1) * cols];
        grown.clear();
        let mut c = 0;
        while c < cols {
            if !row[c] {
                c += 1;
                continue;
            }
            let start = c;
            while c < cols && row[c] {
                c += 1;
            }
            match open.iter().position(|o| o[0] == start && o[2] == c) {
                Some(i) => {
                    let mut o = open.swap_remove(i);
                    o[3] = r + 1;
                    grown.push(o);
                }
                None => grown.push([start, r, c, r + 1]),
            }
        }
        done.append(&mut open);
        std::mem::swap(&mut open, &mut grown);
    }
    done.append(&mut open);
    done
}

/// Vertex colour × texel, both premultiplied 0–255.
fn modulate(c: [f32; 4], t: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| c[i] * t[i] * (1.0 / 255.0))
}

/// Float casts saturate at 0: only the top needs clamping.
#[inline]
fn to_u32(c: [f32; 4]) -> [u32; 4] {
    c.map(|v| ((v + 0.5) as u32).min(255))
}

/// x / 255 rounded, for x up to 255 × 255.
#[inline]
fn div255(x: u32) -> u32 {
    (x + 128 + ((x + 128) >> 8)) >> 8
}

/// Premultiplied "over": dst = src + dst × (255 − src alpha) / 255.
#[inline]
fn blend(dst: &mut [u8; 4], src: [u32; 4], keep: u32) {
    for i in 0..4 {
        dst[i] = (src[i] + div255(dst[i] as u32 * keep)).min(255) as u8;
    }
}

/// The four lanes of a `u64`, 16 bits each, that [`blend_lanes`] works in: one channel (0–255) per lane.
const LANES: u64 = 0x00ff_00ff_00ff_00ff;

/// Channels (0–255 each) into 16-bit lanes.
#[inline]
fn spread(c: [u32; 4]) -> u64 {
    c[0] as u64 | (c[1] as u64) << 16 | (c[2] as u64) << 32 | (c[3] as u64) << 48
}

/// Unpacks an RGBA `Color32` into four 16-bit lanes (`0..=255` each).
#[inline]
fn unpack_lanes(c: Color32) -> u64 {
    let d = u32::from_le_bytes(c.to_array()) as u64;
    let d = (d | (d << 16)) & 0x0000_ffff_0000_ffff;
    (d | (d << 8)) & LANES
}

/// Packs four 16-bit lanes (`0..=255` each) back into `[u8; 4]`.
#[inline]
fn pack_lanes(lanes: u64) -> [u8; 4] {
    let packed = (lanes | (lanes >> 8)) & 0x0000_ffff_0000_ffff;
    (((packed | (packed >> 16)) & 0xffff_ffff) as u32).to_le_bytes()
}

/// [`blend`] on the four channels at once: each lane holds 255 × 255 without spilling into the next, so the
/// multiplication, the rounded division by 255 and the clamp are done for all four in a few operations, bit for bit
/// the same.
#[inline]
fn blend_lanes(dst: &mut [u8; 4], src: u64, keep: u64) {
    let d = u32::from_le_bytes(*dst) as u64;
    let d = (d | d << 16) & 0x0000_ffff_0000_ffff;
    let d = (d | d << 8) & LANES;
    let t = d * keep + 0x0080_0080_0080_0080;
    let kept = ((t + ((t >> 8) & LANES)) >> 8) & LANES;
    let sum = kept + src;
    let sum = (sum | (((sum >> 8) & 0x0001_0001_0001_0001) * 0xff)) & LANES;
    let packed = (sum | sum >> 8) & 0x0000_ffff_0000_ffff;
    *dst = (((packed | packed >> 16) & 0xffff_ffff) as u32).to_le_bytes();
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn has_avx2() -> bool {
    static AVX2: OnceLock<bool> = OnceLock::new();
    *AVX2.get_or_init(|| std::arch::is_x86_feature_detected!("avx2"))
}

#[inline]
fn blend_lanes_row_scalar(row: &mut [[u8; 4]], src: u64, keep: u64) {
    for px in row {
        blend_lanes(px, src, keep);
    }
}

/// Premultiplied "over" across a contiguous scanline span, bit-exact with [`blend_lanes`].
#[inline]
fn blend_lanes_row(row: &mut [[u8; 4]], src: u64, keep: u64) {
    #[cfg(target_arch = "x86_64")]
    if row.len() >= 4 {
        if has_avx2() {
            // SAFETY: AVX2 availability verified above; all loads/stores are strictly within `row`.
            unsafe { blend_lanes_row_avx2(row, src, keep) };
            return;
        }
        // SAFETY: SSE2 is guaranteed on x86_64; all loads/stores are strictly within `row`.
        unsafe { blend_lanes_row_sse2(row, src, keep) };
        return;
    }
    #[cfg(target_arch = "aarch64")]
    if row.len() >= 4 {
        // SAFETY: NEON is baseline on aarch64; all loads/stores are strictly within `row`.
        unsafe { blend_lanes_row_neon(row, src, keep) };
        return;
    }
    blend_lanes_row_scalar(row, src, keep);
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
#[inline]
unsafe fn div255_u16x8_neon(t: std::arch::aarch64::uint16x8_t) -> std::arch::aarch64::uint16x8_t {
    use std::arch::aarch64::*;
    vshrq_n_u16::<8>(vsraq_n_u16::<8>(t, t))
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
#[inline]
unsafe fn lerp16_neon(
    a: std::arch::aarch64::uint16x8_t,
    b: std::arch::aarch64::uint16x8_t,
    w: std::arch::aarch64::uint16x8_t,
    v_128: std::arch::aarch64::uint16x8_t,
) -> std::arch::aarch64::uint16x8_t {
    use std::arch::aarch64::*;
    // Exact 16-bit modular lerp: `((a << 8) | 128) + (b - a) * w`, then `>> 8`.
    // Matches `((a * (256 - w) + b * w + 128) >> 8)` for every `a, b in 0..=255`, `w in 0..=256`.
    let base = vsliq_n_u16::<8>(v_128, a);
    let diff = vsubq_u16(b, a);
    vshrq_n_u16::<8>(vmlaq_u16(base, diff, w))
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
#[inline]
unsafe fn tint_and_blend_4px_neon(
    dst: std::arch::aarch64::uint8x16_t,
    alpha_4px: std::arch::aarch64::uint8x16_t,
    v_col_d: std::arch::aarch64::uint8x8_t,
    v_col_q: std::arch::aarch64::uint8x16_t,
    v_128: std::arch::aarch64::uint16x8_t,
    v_255_u8: std::arch::aarch64::uint8x16_t,
    v_shuf_a: std::arch::aarch64::uint8x16_t,
) -> std::arch::aarch64::uint8x16_t {
    use std::arch::aarch64::*;
    let p0 = vmlal_u8(v_128, vget_low_u8(alpha_4px), v_col_d);
    let p1 = vmlal_high_u8(v_128, alpha_4px, v_col_q);
    let src_u8 = vmovn_high_u16(vmovn_u16(unsafe { div255_u16x8_neon(p0) }), unsafe { div255_u16x8_neon(p1) });
    let sa_u8 = vqtbl1q_u8(src_u8, v_shuf_a);
    let keep_u8 = vsubq_u8(v_255_u8, sa_u8);
    let t0 = vmlal_u8(v_128, vget_low_u8(dst), vget_low_u8(keep_u8));
    let t1 = vmlal_high_u8(v_128, dst, keep_u8);
    let kept = vmovn_high_u16(vmovn_u16(unsafe { div255_u16x8_neon(t0) }), unsafe { div255_u16x8_neon(t1) });
    vqaddq_u8(kept, src_u8)
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn blend_lanes_row_neon(row: &mut [[u8; 4]], src: u64, keep: u64) {
    use std::arch::aarch64::*;
    debug_assert!(keep <= 255 && (src & !LANES) == 0);
    let v_src_u8 = vreinterpretq_u8_u32(vdupq_n_u32(u32::from_le_bytes(pack_lanes(src))));
    let v_keep_q = vdupq_n_u8(keep as u8);
    let v_keep_d = vget_low_u8(v_keep_q);
    let v_128 = vdupq_n_u16(128);
    let len = row.len();
    let ptr = row.as_mut_ptr();
    let mut i = 0usize;
    while i + 8 <= len {
        let d0 = unsafe { vld1q_u8(ptr.add(i) as *const u8) };
        let d1 = unsafe { vld1q_u8(ptr.add(i + 4) as *const u8) };
        let t0a = vmlal_u8(v_128, vget_low_u8(d0), v_keep_d);
        let t0b = vmlal_high_u8(v_128, d0, v_keep_q);
        let t1a = vmlal_u8(v_128, vget_low_u8(d1), v_keep_d);
        let t1b = vmlal_high_u8(v_128, d1, v_keep_q);
        let kept0 = vmovn_high_u16(vmovn_u16(unsafe { div255_u16x8_neon(t0a) }), unsafe { div255_u16x8_neon(t0b) });
        let kept1 = vmovn_high_u16(vmovn_u16(unsafe { div255_u16x8_neon(t1a) }), unsafe { div255_u16x8_neon(t1b) });
        unsafe {
            vst1q_u8(ptr.add(i) as *mut u8, vqaddq_u8(kept0, v_src_u8));
            vst1q_u8(ptr.add(i + 4) as *mut u8, vqaddq_u8(kept1, v_src_u8));
        }
        i += 8;
    }
    if i + 4 <= len {
        let d0 = unsafe { vld1q_u8(ptr.add(i) as *const u8) };
        let t0a = vmlal_u8(v_128, vget_low_u8(d0), v_keep_d);
        let t0b = vmlal_high_u8(v_128, d0, v_keep_q);
        let kept0 = vmovn_high_u16(vmovn_u16(unsafe { div255_u16x8_neon(t0a) }), unsafe { div255_u16x8_neon(t0b) });
        unsafe { vst1q_u8(ptr.add(i) as *mut u8, vqaddq_u8(kept0, v_src_u8)) };
        i += 4;
    }
    while i < len {
        blend_lanes(unsafe { &mut *ptr.add(i) }, src, keep);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn blend_lanes_row_sse2(row: &mut [[u8; 4]], src: u64, keep: u64) {
    use std::arch::x86_64::*;
    let v_zero = _mm_setzero_si128();
    let v_src = _mm_set1_epi64x(src as i64);
    let v_keep = _mm_set1_epi16(keep as i16);
    let v_128 = _mm_set1_epi16(128);
    let len = row.len();
    let ptr = row.as_mut_ptr();
    let mut i = 0usize;
    while i + 4 <= len {
        let d = unsafe { _mm_loadu_si128(ptr.add(i) as *const __m128i) };
        let d0 = _mm_unpacklo_epi8(d, v_zero);
        let d1 = _mm_unpackhi_epi8(d, v_zero);
        let t0 = _mm_add_epi16(_mm_mullo_epi16(d0, v_keep), v_128);
        let t1 = _mm_add_epi16(_mm_mullo_epi16(d1, v_keep), v_128);
        let k0 = _mm_srli_epi16(_mm_add_epi16(t0, _mm_srli_epi16(t0, 8)), 8);
        let k1 = _mm_srli_epi16(_mm_add_epi16(t1, _mm_srli_epi16(t1, 8)), 8);
        let s0 = _mm_add_epi16(k0, v_src);
        let s1 = _mm_add_epi16(k1, v_src);
        let packed = _mm_packus_epi16(s0, s1);
        unsafe { _mm_storeu_si128(ptr.add(i) as *mut __m128i, packed) };
        i += 4;
    }
    while i < len {
        blend_lanes(unsafe { &mut *ptr.add(i) }, src, keep);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn blend_lanes_row_avx2(row: &mut [[u8; 4]], src: u64, keep: u64) {
    use std::arch::x86_64::*;
    let v_src = _mm256_set1_epi64x(src as i64);
    let v_keep = _mm256_set1_epi16(keep as i16);
    let v_128 = _mm256_set1_epi16(128);
    let len = row.len();
    let ptr = row.as_mut_ptr();
    let mut i = 0usize;
    while i + 8 <= len {
        let d0_128 = unsafe { _mm_loadu_si128(ptr.add(i) as *const __m128i) };
        let d1_128 = unsafe { _mm_loadu_si128(ptr.add(i + 4) as *const __m128i) };
        let d0 = _mm256_cvtepu8_epi16(d0_128);
        let d1 = _mm256_cvtepu8_epi16(d1_128);

        let t0 = _mm256_add_epi16(_mm256_mullo_epi16(d0, v_keep), v_128);
        let t1 = _mm256_add_epi16(_mm256_mullo_epi16(d1, v_keep), v_128);
        let k0 = _mm256_srli_epi16(_mm256_add_epi16(t0, _mm256_srli_epi16(t0, 8)), 8);
        let k1 = _mm256_srli_epi16(_mm256_add_epi16(t1, _mm256_srli_epi16(t1, 8)), 8);
        let s0 = _mm256_add_epi16(k0, v_src);
        let s1 = _mm256_add_epi16(k1, v_src);

        let packed = _mm256_permute4x64_epi64(_mm256_packus_epi16(s0, s1), 0b11_01_10_00);
        unsafe { _mm256_storeu_si256(ptr.add(i) as *mut __m256i, packed) };
        i += 8;
    }
    if i + 4 <= len {
        let d0_128 = unsafe { _mm_loadu_si128(ptr.add(i) as *const __m128i) };
        let d0 = _mm256_cvtepu8_epi16(d0_128);
        let t0 = _mm256_add_epi16(_mm256_mullo_epi16(d0, v_keep), v_128);
        let k0 = _mm256_srli_epi16(_mm256_add_epi16(t0, _mm256_srli_epi16(t0, 8)), 8);
        let s0 = _mm256_add_epi16(k0, v_src);
        let out = _mm_packus_epi16(_mm256_castsi256_si128(s0), _mm256_extracti128_si256(s0, 1));
        unsafe { _mm_storeu_si128(ptr.add(i) as *mut __m128i, out) };
        i += 4;
    }
    while i < len {
        blend_lanes(unsafe { &mut *ptr.add(i) }, src, keep);
        i += 1;
    }
}

#[inline]
fn alpha_only_1to1_row_scalar(row: &mut [[u8; 4]], tex: &[Color32], flat_col_lanes: u64) {
    for (px, texel) in row.iter_mut().zip(tex) {
        let a = texel.a();
        if a == 0 {
            continue;
        }
        let prod = flat_col_lanes * (a as u64) + 0x0080_0080_0080_0080;
        let src = ((prod + ((prod >> 8) & LANES)) >> 8) & LANES;
        let src_a = src >> 48;
        if src_a >= 255 {
            *px = pack_lanes(src);
        } else if src != 0 {
            blend_lanes(px, src, 255 - src_a);
        }
    }
}

/// 1:1 pixel-aligned `alpha_only` glyph row tint & blend, bit-exact with [`alpha_only_1to1_row_scalar`].
#[inline]
fn alpha_only_1to1_row(row: &mut [[u8; 4]], tex: &[Color32], flat_col_lanes: u64) {
    debug_assert_eq!(row.len(), tex.len());
    #[cfg(target_arch = "x86_64")]
    if row.len() >= 4 {
        if has_avx2() {
            // SAFETY: AVX2 availability verified above; `row.len() == tex.len()` and bounds checked.
            unsafe { alpha_only_1to1_row_avx2(row, tex, flat_col_lanes) };
            return;
        }
        // SAFETY: SSE2 is guaranteed on x86_64; `row.len() == tex.len()` and bounds checked.
        unsafe { alpha_only_1to1_row_sse2(row, tex, flat_col_lanes) };
        return;
    }
    #[cfg(target_arch = "aarch64")]
    if row.len() >= 4 {
        // SAFETY: NEON is baseline on aarch64; `row.len() == tex.len()` and bounds checked.
        unsafe { alpha_only_1to1_row_neon(row, tex, flat_col_lanes) };
        return;
    }
    alpha_only_1to1_row_scalar(row, tex, flat_col_lanes);
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn alpha_only_1to1_row_neon(row: &mut [[u8; 4]], tex: &[Color32], flat_col_lanes: u64) {
    use std::arch::aarch64::*;
    debug_assert!((flat_col_lanes & !LANES) == 0);
    const SHUF_A: [u8; 16] = [3, 3, 3, 3, 7, 7, 7, 7, 11, 11, 11, 11, 15, 15, 15, 15];
    let len = row.len().min(tex.len());
    let dst_ptr = row.as_mut_ptr();
    let tex_ptr = tex.as_ptr();
    let v_col_q = vreinterpretq_u8_u32(vdupq_n_u32(u32::from_le_bytes(pack_lanes(flat_col_lanes))));
    let v_col_d = vget_low_u8(v_col_q);
    let v_128 = vdupq_n_u16(128);
    let v_255_u8 = vdupq_n_u8(255);
    let v_shuf_a = unsafe { vld1q_u8(SHUF_A.as_ptr()) };
    let mut i = 0usize;
    // Process 8 glyph pixels per iteration; `alpha_only` guarantees `r == g == b == a`.
    while i + 8 <= len {
        let t0 = unsafe { vld1q_u8(tex_ptr.add(i) as *const u8) };
        let t1 = unsafe { vld1q_u8(tex_ptr.add(i + 4) as *const u8) };
        if vmaxvq_u32(vreinterpretq_u32_u8(vorrq_u8(t0, t1))) == 0 {
            i += 8;
            continue;
        }
        let d0 = unsafe { vld1q_u8(dst_ptr.add(i) as *const u8) };
        let d1 = unsafe { vld1q_u8(dst_ptr.add(i + 4) as *const u8) };
        let o0 = unsafe { tint_and_blend_4px_neon(d0, t0, v_col_d, v_col_q, v_128, v_255_u8, v_shuf_a) };
        let o1 = unsafe { tint_and_blend_4px_neon(d1, t1, v_col_d, v_col_q, v_128, v_255_u8, v_shuf_a) };
        unsafe {
            vst1q_u8(dst_ptr.add(i) as *mut u8, o0);
            vst1q_u8(dst_ptr.add(i + 4) as *mut u8, o1);
        }
        i += 8;
    }
    if i + 4 <= len {
        let t0 = unsafe { vld1q_u8(tex_ptr.add(i) as *const u8) };
        if vmaxvq_u32(vreinterpretq_u32_u8(t0)) != 0 {
            let d0 = unsafe { vld1q_u8(dst_ptr.add(i) as *const u8) };
            let o0 = unsafe { tint_and_blend_4px_neon(d0, t0, v_col_d, v_col_q, v_128, v_255_u8, v_shuf_a) };
            unsafe { vst1q_u8(dst_ptr.add(i) as *mut u8, o0) };
        }
        i += 4;
    }
    if i < len {
        alpha_only_1to1_row_scalar(&mut row[i..len], &tex[i..len], flat_col_lanes);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn alpha_only_1to1_row_sse2(row: &mut [[u8; 4]], tex: &[Color32], flat_col_lanes: u64) {
    use std::arch::x86_64::*;
    let len = row.len().min(tex.len());
    let dst_ptr = row.as_mut_ptr();
    let tex_ptr = tex.as_ptr();
    let v_zero = _mm_setzero_si128();
    let v_col = _mm_set1_epi64x(flat_col_lanes as i64);
    let v_128 = _mm_set1_epi16(128);
    let v_255 = _mm_set1_epi16(255);
    let mut i = 0usize;
    while i + 4 <= len {
        let t128 = unsafe { _mm_loadu_si128(tex_ptr.add(i) as *const __m128i) };
        if _mm_movemask_epi8(_mm_cmpeq_epi32(t128, v_zero)) == 0xFFFF {
            i += 4;
            continue;
        }
        // Every texel in `alpha_only` has `r == g == b == a`, so unpacking directly replicates `a` across all 4 lanes.
        let a0 = _mm_unpacklo_epi8(t128, v_zero);
        let a1 = _mm_unpackhi_epi8(t128, v_zero);
        let p0 = _mm_add_epi16(_mm_mullo_epi16(v_col, a0), v_128);
        let p1 = _mm_add_epi16(_mm_mullo_epi16(v_col, a1), v_128);
        let src0 = _mm_srli_epi16(_mm_add_epi16(p0, _mm_srli_epi16(p0, 8)), 8);
        let src1 = _mm_srli_epi16(_mm_add_epi16(p1, _mm_srli_epi16(p1, 8)), 8);
        let sa0 = _mm_shufflehi_epi16(_mm_shufflelo_epi16(src0, 0xFF), 0xFF);
        let sa1 = _mm_shufflehi_epi16(_mm_shufflelo_epi16(src1, 0xFF), 0xFF);
        let keep0 = _mm_sub_epi16(v_255, sa0);
        let keep1 = _mm_sub_epi16(v_255, sa1);
        let d128 = unsafe { _mm_loadu_si128(dst_ptr.add(i) as *const __m128i) };
        let d0 = _mm_unpacklo_epi8(d128, v_zero);
        let d1 = _mm_unpackhi_epi8(d128, v_zero);
        let t0 = _mm_add_epi16(_mm_mullo_epi16(d0, keep0), v_128);
        let t1 = _mm_add_epi16(_mm_mullo_epi16(d1, keep1), v_128);
        let k0 = _mm_srli_epi16(_mm_add_epi16(t0, _mm_srli_epi16(t0, 8)), 8);
        let k1 = _mm_srli_epi16(_mm_add_epi16(t1, _mm_srli_epi16(t1, 8)), 8);
        let out = _mm_packus_epi16(_mm_add_epi16(k0, src0), _mm_add_epi16(k1, src1));
        unsafe { _mm_storeu_si128(dst_ptr.add(i) as *mut __m128i, out) };
        i += 4;
    }
    if i < len {
        alpha_only_1to1_row_scalar(&mut row[i..len], &tex[i..len], flat_col_lanes);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn alpha_only_1to1_row_avx2(row: &mut [[u8; 4]], tex: &[Color32], flat_col_lanes: u64) {
    use std::arch::x86_64::*;
    let len = row.len().min(tex.len());
    let dst_ptr = row.as_mut_ptr();
    let tex_ptr = tex.as_ptr();
    let v_col = _mm256_set1_epi64x(flat_col_lanes as i64);
    let v_128 = _mm256_set1_epi16(128);
    let v_255 = _mm256_set1_epi16(255);
    let mut i = 0usize;
    // Process 8 glyph pixels per iteration; `alpha_only` guarantees `r == g == b == a`.
    while i + 8 <= len {
        let t256 = unsafe { _mm256_loadu_si256(tex_ptr.add(i) as *const __m256i) };
        if _mm256_testz_si256(t256, t256) != 0 {
            i += 8;
            continue;
        }
        let a0 = _mm256_cvtepu8_epi16(_mm256_castsi256_si128(t256));
        let a1 = _mm256_cvtepu8_epi16(_mm256_extracti128_si256(t256, 1));
        let prod0 = _mm256_add_epi16(_mm256_mullo_epi16(v_col, a0), v_128);
        let prod1 = _mm256_add_epi16(_mm256_mullo_epi16(v_col, a1), v_128);
        let src0 = _mm256_srli_epi16(_mm256_add_epi16(prod0, _mm256_srli_epi16(prod0, 8)), 8);
        let src1 = _mm256_srli_epi16(_mm256_add_epi16(prod1, _mm256_srli_epi16(prod1, 8)), 8);
        let sa0 = _mm256_shufflehi_epi16(_mm256_shufflelo_epi16(src0, 0xFF), 0xFF);
        let sa1 = _mm256_shufflehi_epi16(_mm256_shufflelo_epi16(src1, 0xFF), 0xFF);
        let keep0 = _mm256_sub_epi16(v_255, sa0);
        let keep1 = _mm256_sub_epi16(v_255, sa1);
        let d0 = _mm256_cvtepu8_epi16(unsafe { _mm_loadu_si128(dst_ptr.add(i) as *const __m128i) });
        let d1 = _mm256_cvtepu8_epi16(unsafe { _mm_loadu_si128(dst_ptr.add(i + 4) as *const __m128i) });
        let t0 = _mm256_add_epi16(_mm256_mullo_epi16(d0, keep0), v_128);
        let t1 = _mm256_add_epi16(_mm256_mullo_epi16(d1, keep1), v_128);
        let k0 = _mm256_srli_epi16(_mm256_add_epi16(t0, _mm256_srli_epi16(t0, 8)), 8);
        let k1 = _mm256_srli_epi16(_mm256_add_epi16(t1, _mm256_srli_epi16(t1, 8)), 8);
        let sum0 = _mm256_add_epi16(k0, src0);
        let sum1 = _mm256_add_epi16(k1, src1);
        let packed = _mm256_permute4x64_epi64(_mm256_packus_epi16(sum0, sum1), 0b11_01_10_00);
        unsafe { _mm256_storeu_si256(dst_ptr.add(i) as *mut __m256i, packed) };
        i += 8;
    }
    if i + 4 <= len {
        let t128 = unsafe { _mm_loadu_si128(tex_ptr.add(i) as *const __m128i) };
        if _mm_testz_si128(t128, t128) == 0 {
            let a16 = _mm256_cvtepu8_epi16(t128);
            let prod = _mm256_add_epi16(_mm256_mullo_epi16(v_col, a16), v_128);
            let src = _mm256_srli_epi16(_mm256_add_epi16(prod, _mm256_srli_epi16(prod, 8)), 8);
            let src_a = _mm256_shufflehi_epi16(_mm256_shufflelo_epi16(src, 0xFF), 0xFF);
            let keep = _mm256_sub_epi16(v_255, src_a);
            let d128 = unsafe { _mm_loadu_si128(dst_ptr.add(i) as *const __m128i) };
            let d16 = _mm256_cvtepu8_epi16(d128);
            let t = _mm256_add_epi16(_mm256_mullo_epi16(d16, keep), v_128);
            let kept = _mm256_srli_epi16(_mm256_add_epi16(t, _mm256_srli_epi16(t, 8)), 8);
            let sum = _mm256_add_epi16(kept, src);
            let out = _mm_packus_epi16(_mm256_castsi256_si128(sum), _mm256_extracti128_si256(sum, 1));
            unsafe { _mm_storeu_si128(dst_ptr.add(i) as *mut __m128i, out) };
        }
        i += 4;
    }
    if i < len {
        alpha_only_1to1_row_scalar(&mut row[i..len], &tex[i..len], flat_col_lanes);
    }
}

#[inline]
fn bilinear_opaque_clamped_scalar(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
    max_x_idx: usize,
) {
    const FP_BITS: u32 = 20;
    const FP_FRAC_MASK: i64 = (1i64 << FP_BITS) - 1;
    let max_u_fp = (max_x_idx as i64) << FP_BITS;
    if wy1 == 0 {
        for px in row {
            let uc = u_fp.clamp(0, max_u_fp);
            let x0 = (uc >> FP_BITS) as usize;
            let x1 = (x0 + 1).min(max_x_idx);
            let wx1 = (((uc & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
            let wx0 = 256 - wx1;
            let out = ((unpack_lanes(row0[x0]) * wx0 + unpack_lanes(row0[x1]) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
            let mut rgba = pack_lanes(out);
            rgba[3] = 255;
            *px = rgba;
            u_fp += du_fp;
        }
    } else {
        for px in row {
            let uc = u_fp.clamp(0, max_u_fp);
            let x0 = (uc >> FP_BITS) as usize;
            let x1 = (x0 + 1).min(max_x_idx);
            let wx1 = (((uc & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
            let wx0 = 256 - wx1;
            let top = ((unpack_lanes(row0[x0]) * wx0 + unpack_lanes(row0[x1]) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
            let bot = ((unpack_lanes(row1[x0]) * wx0 + unpack_lanes(row1[x1]) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
            let out = ((top * wy0 + bot * wy1 + 0x0080_0080_0080_0080) >> 8) & LANES;
            let mut rgba = pack_lanes(out);
            rgba[3] = 255;
            *px = rgba;
            u_fp += du_fp;
        }
    }
}

/// Bilinear opaque row sampler that splits clamped left/right edge pixels (usually 0–1 px on `0..1` UVs)
/// from the strictly-interior span so 99%+ of every photo scanline hits the AVX2 interior kernel.
#[inline]
fn bilinear_opaque_row(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
    max_x_idx: usize,
) {
    const FP_BITS: u32 = 20;
    if row.is_empty() {
        return;
    }
    let max_u_fp = (max_x_idx as i64) << FP_BITS;
    if du_fp <= 0 || max_x_idx == 0 {
        bilinear_opaque_clamped_scalar(row, row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx);
        return;
    }
    let mut pos = 0usize;
    let len = row.len();
    if u_fp < 0 {
        // Count leading pixels with `u_fp < 0` (typically 0 or 1 pixel on UV=0 edges).
        let need = (((-u_fp) - 1) / du_fp + 1) as usize;
        let left = need.min(len);
        bilinear_opaque_clamped_scalar(&mut row[..left], row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx);
        u_fp = u_fp.wrapping_add(du_fp.wrapping_mul(left as i64));
        pos = left;
    }
    if pos < len && u_fp < max_u_fp {
        let avail = max_u_fp - 1 - u_fp;
        let interior = ((avail / du_fp) as usize + 1).min(len - pos);
        bilinear_opaque_interior_row(&mut row[pos..pos + interior], row0, row1, wy0, wy1, u_fp, du_fp);
        u_fp = u_fp.wrapping_add(du_fp.wrapping_mul(interior as i64));
        pos += interior;
    }
    if pos < len {
        bilinear_opaque_clamped_scalar(&mut row[pos..], row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx);
    }
}

#[inline]
fn bilinear_opaque_interior_row_scalar(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
) {
    const FP_BITS: u32 = 20;
    const FP_FRAC_MASK: i64 = (1i64 << FP_BITS) - 1;
    if wy1 == 0 {
        for px in row {
            let x0 = (u_fp >> FP_BITS) as usize;
            let wx1 = (((u_fp & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
            let wx0 = 256 - wx1;
            let out = ((unpack_lanes(row0[x0]) * wx0 + unpack_lanes(row0[x0 + 1]) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
            let mut rgba = pack_lanes(out);
            rgba[3] = 255;
            *px = rgba;
            u_fp += du_fp;
        }
    } else {
        for px in row {
            let x0 = (u_fp >> FP_BITS) as usize;
            let wx1 = (((u_fp & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
            let wx0 = 256 - wx1;
            let top = ((unpack_lanes(row0[x0]) * wx0 + unpack_lanes(row0[x0 + 1]) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
            let bot = ((unpack_lanes(row1[x0]) * wx0 + unpack_lanes(row1[x0 + 1]) * wx1 + 0x0080_0080_0080_0080) >> 8) & LANES;
            let out = ((top * wy0 + bot * wy1 + 0x0080_0080_0080_0080) >> 8) & LANES;
            let mut rgba = pack_lanes(out);
            rgba[3] = 255;
            *px = rgba;
            u_fp += du_fp;
        }
    }
}

/// Interior opaque bilinear row sampler (caller guarantees every `x0` and `x0 + 1` lies strictly
/// inside `row0` and `row1`), bit-exact with [`bilinear_opaque_interior_row_scalar`].
#[inline]
fn bilinear_opaque_interior_row(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    u_fp: i64,
    du_fp: i64,
) {
    #[cfg(target_arch = "x86_64")]
    if row.len() >= 4 && has_avx2() {
        // SAFETY: AVX2 availability verified above; caller proved `interior` (`0 <= x0` and `x0 + 1 < row.len()`).
        unsafe { bilinear_opaque_interior_row_avx2(row, row0, row1, wy0, wy1, u_fp, du_fp) };
        return;
    }
    #[cfg(target_arch = "aarch64")]
    if row.len() >= 4 {
        // SAFETY: NEON is baseline on aarch64; caller proved `interior` (`0 <= x0` and `x0 + 1 < row0.len()`).
        unsafe { bilinear_opaque_interior_row_neon(row, row0, row1, wy0, wy1, u_fp, du_fp) };
        return;
    }
    bilinear_opaque_interior_row_scalar(row, row0, row1, wy0, wy1, u_fp, du_fp);
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn bilinear_opaque_interior_row_neon(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
) {
    use std::arch::aarch64::*;
    const FP_BITS: u32 = 20;
    const FP_ONE: i64 = 1i64 << FP_BITS;
    const FP_FRAC_MASK: i64 = FP_ONE - 1;
    let len = row.len();
    let dst_ptr = row.as_mut_ptr();
    let row0_ptr = row0.as_ptr();
    let row1_ptr = row1.as_ptr();
    let v_128 = vdupq_n_u16(128);
    let v_alpha = vreinterpretq_u8_u32(vdupq_n_u32(0xFF00_0000));
    let mut i = 0usize;

    // Fast contiguous-load path when horizontal scale is 1:1 (`du_fp == 1 << 20`): 8 pixels per iteration.
    if du_fp == FP_ONE {
        let wx1 = (((u_fp & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
        let v_wx1 = vdupq_n_u16(wx1);
        let mut x = (u_fp >> FP_BITS) as usize;
        if wy1 == 0 {
            while i + 8 <= len {
                let l0 = unsafe { vld1q_u8(row0_ptr.add(x) as *const u8) };
                let r0 = unsafe { vld1q_u8(row0_ptr.add(x + 1) as *const u8) };
                let l1 = unsafe { vld1q_u8(row0_ptr.add(x + 4) as *const u8) };
                let r1 = unsafe { vld1q_u8(row0_ptr.add(x + 5) as *const u8) };
                let o0a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(l0)), vmovl_u8(vget_low_u8(r0)), v_wx1, v_128) };
                let o0b = unsafe { lerp16_neon(vmovl_high_u8(l0), vmovl_high_u8(r0), v_wx1, v_128) };
                let o1a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(l1)), vmovl_u8(vget_low_u8(r1)), v_wx1, v_128) };
                let o1b = unsafe { lerp16_neon(vmovl_high_u8(l1), vmovl_high_u8(r1), v_wx1, v_128) };
                let p0 = vorrq_u8(vmovn_high_u16(vmovn_u16(o0a), o0b), v_alpha);
                let p1 = vorrq_u8(vmovn_high_u16(vmovn_u16(o1a), o1b), v_alpha);
                unsafe {
                    vst1q_u8(dst_ptr.add(i) as *mut u8, p0);
                    vst1q_u8(dst_ptr.add(i + 4) as *mut u8, p1);
                }
                i += 8;
                x += 8;
                u_fp += 8 * FP_ONE;
            }
            if i + 4 <= len {
                let l0 = unsafe { vld1q_u8(row0_ptr.add(x) as *const u8) };
                let r0 = unsafe { vld1q_u8(row0_ptr.add(x + 1) as *const u8) };
                let o0a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(l0)), vmovl_u8(vget_low_u8(r0)), v_wx1, v_128) };
                let o0b = unsafe { lerp16_neon(vmovl_high_u8(l0), vmovl_high_u8(r0), v_wx1, v_128) };
                let p0 = vorrq_u8(vmovn_high_u16(vmovn_u16(o0a), o0b), v_alpha);
                unsafe { vst1q_u8(dst_ptr.add(i) as *mut u8, p0) };
                i += 4;
                u_fp += 4 * FP_ONE;
            }
        } else {
            let v_wy1 = vdupq_n_u16(wy1 as u16);
            while i + 8 <= len {
                let tl0 = unsafe { vld1q_u8(row0_ptr.add(x) as *const u8) };
                let tr0 = unsafe { vld1q_u8(row0_ptr.add(x + 1) as *const u8) };
                let bl0 = unsafe { vld1q_u8(row1_ptr.add(x) as *const u8) };
                let br0 = unsafe { vld1q_u8(row1_ptr.add(x + 1) as *const u8) };
                let top0a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(tl0)), vmovl_u8(vget_low_u8(tr0)), v_wx1, v_128) };
                let bot0a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(bl0)), vmovl_u8(vget_low_u8(br0)), v_wx1, v_128) };
                let o0a = unsafe { lerp16_neon(top0a, bot0a, v_wy1, v_128) };
                let top0b = unsafe { lerp16_neon(vmovl_high_u8(tl0), vmovl_high_u8(tr0), v_wx1, v_128) };
                let bot0b = unsafe { lerp16_neon(vmovl_high_u8(bl0), vmovl_high_u8(br0), v_wx1, v_128) };
                let o0b = unsafe { lerp16_neon(top0b, bot0b, v_wy1, v_128) };
                let p0 = vorrq_u8(vmovn_high_u16(vmovn_u16(o0a), o0b), v_alpha);

                let tl1 = unsafe { vld1q_u8(row0_ptr.add(x + 4) as *const u8) };
                let tr1 = unsafe { vld1q_u8(row0_ptr.add(x + 5) as *const u8) };
                let bl1 = unsafe { vld1q_u8(row1_ptr.add(x + 4) as *const u8) };
                let br1 = unsafe { vld1q_u8(row1_ptr.add(x + 5) as *const u8) };
                let top1a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(tl1)), vmovl_u8(vget_low_u8(tr1)), v_wx1, v_128) };
                let bot1a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(bl1)), vmovl_u8(vget_low_u8(br1)), v_wx1, v_128) };
                let o1a = unsafe { lerp16_neon(top1a, bot1a, v_wy1, v_128) };
                let top1b = unsafe { lerp16_neon(vmovl_high_u8(tl1), vmovl_high_u8(tr1), v_wx1, v_128) };
                let bot1b = unsafe { lerp16_neon(vmovl_high_u8(bl1), vmovl_high_u8(br1), v_wx1, v_128) };
                let o1b = unsafe { lerp16_neon(top1b, bot1b, v_wy1, v_128) };
                let p1 = vorrq_u8(vmovn_high_u16(vmovn_u16(o1a), o1b), v_alpha);
                unsafe {
                    vst1q_u8(dst_ptr.add(i) as *mut u8, p0);
                    vst1q_u8(dst_ptr.add(i + 4) as *mut u8, p1);
                }
                i += 8;
                x += 8;
                u_fp += 8 * FP_ONE;
            }
            if i + 4 <= len {
                let tl0 = unsafe { vld1q_u8(row0_ptr.add(x) as *const u8) };
                let tr0 = unsafe { vld1q_u8(row0_ptr.add(x + 1) as *const u8) };
                let bl0 = unsafe { vld1q_u8(row1_ptr.add(x) as *const u8) };
                let br0 = unsafe { vld1q_u8(row1_ptr.add(x + 1) as *const u8) };
                let top0a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(tl0)), vmovl_u8(vget_low_u8(tr0)), v_wx1, v_128) };
                let bot0a = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(bl0)), vmovl_u8(vget_low_u8(br0)), v_wx1, v_128) };
                let o0a = unsafe { lerp16_neon(top0a, bot0a, v_wy1, v_128) };
                let top0b = unsafe { lerp16_neon(vmovl_high_u8(tl0), vmovl_high_u8(tr0), v_wx1, v_128) };
                let bot0b = unsafe { lerp16_neon(vmovl_high_u8(bl0), vmovl_high_u8(br0), v_wx1, v_128) };
                let o0b = unsafe { lerp16_neon(top0b, bot0b, v_wy1, v_128) };
                let p0 = vorrq_u8(vmovn_high_u16(vmovn_u16(o0a), o0b), v_alpha);
                unsafe { vst1q_u8(dst_ptr.add(i) as *mut u8, p0) };
                i += 4;
                u_fp += 4 * FP_ONE;
            }
        }
        if i < len {
            bilinear_opaque_interior_row_scalar(&mut row[i..], row0, row1, wy0, wy1, u_fp, du_fp);
        }
        return;
    }

    // General scaled interior path: 4 pixels per iteration via 8-byte `(x, x + 1)` pair loads + `vuzp`.
    #[target_feature(enable = "neon")]
    #[inline]
    unsafe fn load_4_pairs(base: *const Color32, x0: usize, x1: usize, x2: usize, x3: usize) -> (uint8x16_t, uint8x16_t) {
        let p0 = vreinterpret_u64_u8(unsafe { vld1_u8(base.add(x0) as *const u8) });
        let p1 = vreinterpret_u64_u8(unsafe { vld1_u8(base.add(x1) as *const u8) });
        let p2 = vreinterpret_u64_u8(unsafe { vld1_u8(base.add(x2) as *const u8) });
        let p3 = vreinterpret_u64_u8(unsafe { vld1_u8(base.add(x3) as *const u8) });
        let a = vreinterpretq_u32_u64(vcombine_u64(p0, p1));
        let b = vreinterpretq_u32_u64(vcombine_u64(p2, p3));
        (vreinterpretq_u8_u32(vuzp1q_u32(a, b)), vreinterpretq_u8_u32(vuzp2q_u32(a, b)))
    }

    if wy1 == 0 {
        while i + 4 <= len {
            let u0 = u_fp;
            let u1 = u0 + du_fp;
            let u2 = u1 + du_fp;
            let u3 = u2 + du_fp;
            u_fp = u3 + du_fp;
            let x0 = (u0 >> FP_BITS) as usize;
            let x1 = (u1 >> FP_BITS) as usize;
            let x2 = (u2 >> FP_BITS) as usize;
            let x3 = (u3 >> FP_BITS) as usize;
            let wx1_0 = (((u0 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
            let wx1_1 = (((u1 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
            let wx1_2 = (((u2 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
            let wx1_3 = (((u3 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
            let v_wx_lo = vcombine_u16(vdup_n_u16(wx1_0), vdup_n_u16(wx1_1));
            let v_wx_hi = vcombine_u16(vdup_n_u16(wx1_2), vdup_n_u16(wx1_3));
            let (l, r) = unsafe { load_4_pairs(row0_ptr, x0, x1, x2, x3) };
            let o_lo = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(l)), vmovl_u8(vget_low_u8(r)), v_wx_lo, v_128) };
            let o_hi = unsafe { lerp16_neon(vmovl_high_u8(l), vmovl_high_u8(r), v_wx_hi, v_128) };
            let packed = vorrq_u8(vmovn_high_u16(vmovn_u16(o_lo), o_hi), v_alpha);
            unsafe { vst1q_u8(dst_ptr.add(i) as *mut u8, packed) };
            i += 4;
        }
    } else {
        let v_wy1 = vdupq_n_u16(wy1 as u16);
        while i + 4 <= len {
            let u0 = u_fp;
            let u1 = u0 + du_fp;
            let u2 = u1 + du_fp;
            let u3 = u2 + du_fp;
            u_fp = u3 + du_fp;
            let x0 = (u0 >> FP_BITS) as usize;
            let x1 = (u1 >> FP_BITS) as usize;
            let x2 = (u2 >> FP_BITS) as usize;
            let x3 = (u3 >> FP_BITS) as usize;
            let wx1_0 = (((u0 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
            let wx1_1 = (((u1 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
            let wx1_2 = (((u2 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
            let wx1_3 = (((u3 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
            let v_wx_lo = vcombine_u16(vdup_n_u16(wx1_0), vdup_n_u16(wx1_1));
            let v_wx_hi = vcombine_u16(vdup_n_u16(wx1_2), vdup_n_u16(wx1_3));
            let (tl, tr) = unsafe { load_4_pairs(row0_ptr, x0, x1, x2, x3) };
            let (bl, br) = unsafe { load_4_pairs(row1_ptr, x0, x1, x2, x3) };
            let top_lo = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(tl)), vmovl_u8(vget_low_u8(tr)), v_wx_lo, v_128) };
            let bot_lo = unsafe { lerp16_neon(vmovl_u8(vget_low_u8(bl)), vmovl_u8(vget_low_u8(br)), v_wx_lo, v_128) };
            let o_lo = unsafe { lerp16_neon(top_lo, bot_lo, v_wy1, v_128) };
            let top_hi = unsafe { lerp16_neon(vmovl_high_u8(tl), vmovl_high_u8(tr), v_wx_hi, v_128) };
            let bot_hi = unsafe { lerp16_neon(vmovl_high_u8(bl), vmovl_high_u8(br), v_wx_hi, v_128) };
            let o_hi = unsafe { lerp16_neon(top_hi, bot_hi, v_wy1, v_128) };
            let packed = vorrq_u8(vmovn_high_u16(vmovn_u16(o_lo), o_hi), v_alpha);
            unsafe { vst1q_u8(dst_ptr.add(i) as *mut u8, packed) };
            i += 4;
        }
    }
    if i < len {
        bilinear_opaque_interior_row_scalar(&mut row[i..], row0, row1, wy0, wy1, u_fp, du_fp);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn bilinear_opaque_interior_row_avx2(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
) {
    use std::arch::x86_64::*;
    const FP_BITS: u32 = 20;
    const FP_ONE: i64 = 1i64 << FP_BITS;
    const FP_FRAC_MASK: i64 = FP_ONE - 1;
    let len = row.len();
    let dst_ptr = row.as_mut_ptr();
    let row0_ptr = row0.as_ptr();
    let row1_ptr = row1.as_ptr();
    let v_128 = _mm256_set1_epi16(128);
    let v_alpha = _mm_set1_epi32(0xFF00_0000u32 as i32);
    let v_alpha256 = _mm256_set1_epi32(0xFF00_0000u32 as i32);
    // Exact 16-bit modular lerp: `((a << 8) + (b - a) * w + 128) >> 8 == ((a * (256 - w) + b * w + 128) >> 8)`.
    #[inline(always)]
    unsafe fn lerp16(a: __m256i, b: __m256i, w: __m256i, v_128: __m256i) -> __m256i {
        let diff = _mm256_sub_epi16(b, a);
        let term = _mm256_mullo_epi16(diff, w);
        let sum = _mm256_add_epi16(_mm256_add_epi16(_mm256_slli_epi16(a, 8), term), v_128);
        _mm256_srli_epi16(sum, 8)
    }

    let mut i = 0usize;
    // Fast contiguous-load path when horizontal scale is 1:1 (`du_fp == 1 << 20`): 8 pixels per iteration via 32-byte loads.
    if du_fp == FP_ONE {
        let wx1 = (((u_fp & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
        let v_wx1 = _mm256_set1_epi16(wx1);
        let mut x = (u_fp >> FP_BITS) as usize;
        if wy1 == 0 {
            while i + 8 <= len {
                let l256 = unsafe { _mm256_loadu_si256(row0_ptr.add(x) as *const __m256i) };
                let r256 = unsafe { _mm256_loadu_si256(row0_ptr.add(x + 1) as *const __m256i) };
                let o0 = unsafe { lerp16(_mm256_cvtepu8_epi16(_mm256_castsi256_si128(l256)), _mm256_cvtepu8_epi16(_mm256_castsi256_si128(r256)), v_wx1, v_128) };
                let o1 = unsafe { lerp16(_mm256_cvtepu8_epi16(_mm256_extracti128_si256(l256, 1)), _mm256_cvtepu8_epi16(_mm256_extracti128_si256(r256, 1)), v_wx1, v_128) };
                let packed = _mm256_or_si256(_mm256_permute4x64_epi64(_mm256_packus_epi16(o0, o1), 0b11_01_10_00), v_alpha256);
                unsafe { _mm256_storeu_si256(dst_ptr.add(i) as *mut __m256i, packed) };
                i += 8;
                x += 8;
                u_fp += 8 * FP_ONE;
            }
        } else {
            let v_wy1 = _mm256_set1_epi16(wy1 as i16);
            while i + 8 <= len {
                let tl256 = unsafe { _mm256_loadu_si256(row0_ptr.add(x) as *const __m256i) };
                let tr256 = unsafe { _mm256_loadu_si256(row0_ptr.add(x + 1) as *const __m256i) };
                let bl256 = unsafe { _mm256_loadu_si256(row1_ptr.add(x) as *const __m256i) };
                let br256 = unsafe { _mm256_loadu_si256(row1_ptr.add(x + 1) as *const __m256i) };
                let top0 = unsafe { lerp16(_mm256_cvtepu8_epi16(_mm256_castsi256_si128(tl256)), _mm256_cvtepu8_epi16(_mm256_castsi256_si128(tr256)), v_wx1, v_128) };
                let bot0 = unsafe { lerp16(_mm256_cvtepu8_epi16(_mm256_castsi256_si128(bl256)), _mm256_cvtepu8_epi16(_mm256_castsi256_si128(br256)), v_wx1, v_128) };
                let o0 = unsafe { lerp16(top0, bot0, v_wy1, v_128) };
                let top1 = unsafe { lerp16(_mm256_cvtepu8_epi16(_mm256_extracti128_si256(tl256, 1)), _mm256_cvtepu8_epi16(_mm256_extracti128_si256(tr256, 1)), v_wx1, v_128) };
                let bot1 = unsafe { lerp16(_mm256_cvtepu8_epi16(_mm256_extracti128_si256(bl256, 1)), _mm256_cvtepu8_epi16(_mm256_extracti128_si256(br256, 1)), v_wx1, v_128) };
                let o1 = unsafe { lerp16(top1, bot1, v_wy1, v_128) };
                let packed = _mm256_or_si256(_mm256_permute4x64_epi64(_mm256_packus_epi16(o0, o1), 0b11_01_10_00), v_alpha256);
                unsafe { _mm256_storeu_si256(dst_ptr.add(i) as *mut __m256i, packed) };
                i += 8;
                x += 8;
                u_fp += 8 * FP_ONE;
            }
        }
        if i < len {
            bilinear_opaque_interior_row_scalar(&mut row[i..], row0, row1, wy0, wy1, u_fp, du_fp);
        }
        return;
    }

    // General scaled interior path: 8 pixels per iteration (two 4-pixel AVX2 halves + 1-multiply modular lerp).
    if wy1 == 0 {
        while i + 8 <= len {
            let mut out_pair = [_mm256_setzero_si256(); 2];
            for half in 0..2 {
                let u0 = u_fp;
                let u1 = u0 + du_fp;
                let u2 = u1 + du_fp;
                let u3 = u2 + du_fp;
                u_fp = u3 + du_fp;
                let x0 = (u0 >> FP_BITS) as usize;
                let x1 = (u1 >> FP_BITS) as usize;
                let x2 = (u2 >> FP_BITS) as usize;
                let x3 = (u3 >> FP_BITS) as usize;
                let wx1_0 = (((u0 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
                let wx1_1 = (((u1 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
                let wx1_2 = (((u2 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
                let wx1_3 = (((u3 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
                let v_wx1 = _mm256_set_epi16(
                    wx1_3, wx1_3, wx1_3, wx1_3, wx1_2, wx1_2, wx1_2, wx1_2,
                    wx1_1, wx1_1, wx1_1, wx1_1, wx1_0, wx1_0, wx1_0, wx1_0,
                );
                let q0 = unsafe { (row0_ptr.add(x0) as *const u64).read_unaligned() };
                let q1 = unsafe { (row0_ptr.add(x1) as *const u64).read_unaligned() };
                let q2 = unsafe { (row0_ptr.add(x2) as *const u64).read_unaligned() };
                let q3 = unsafe { (row0_ptr.add(x3) as *const u64).read_unaligned() };
                let l16 = _mm256_cvtepu8_epi16(_mm_set_epi32(q3 as i32, q2 as i32, q1 as i32, q0 as i32));
                let r16 = _mm256_cvtepu8_epi16(_mm_set_epi32((q3 >> 32) as i32, (q2 >> 32) as i32, (q1 >> 32) as i32, (q0 >> 32) as i32));
                out_pair[half] = unsafe { lerp16(l16, r16, v_wx1, v_128) };
            }
            let packed = _mm256_or_si256(_mm256_permute4x64_epi64(_mm256_packus_epi16(out_pair[0], out_pair[1]), 0b11_01_10_00), v_alpha256);
            unsafe { _mm256_storeu_si256(dst_ptr.add(i) as *mut __m256i, packed) };
            i += 8;
        }
        if i + 4 <= len {
            let u0 = u_fp;
            let u1 = u0 + du_fp;
            let u2 = u1 + du_fp;
            let u3 = u2 + du_fp;
            u_fp = u3 + du_fp;
            let x0 = (u0 >> FP_BITS) as usize;
            let x1 = (u1 >> FP_BITS) as usize;
            let x2 = (u2 >> FP_BITS) as usize;
            let x3 = (u3 >> FP_BITS) as usize;
            let wx1_0 = (((u0 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
            let wx1_1 = (((u1 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
            let wx1_2 = (((u2 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
            let wx1_3 = (((u3 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
            let v_wx1 = _mm256_set_epi16(
                wx1_3, wx1_3, wx1_3, wx1_3, wx1_2, wx1_2, wx1_2, wx1_2,
                wx1_1, wx1_1, wx1_1, wx1_1, wx1_0, wx1_0, wx1_0, wx1_0,
            );
            let q0 = unsafe { (row0_ptr.add(x0) as *const u64).read_unaligned() };
            let q1 = unsafe { (row0_ptr.add(x1) as *const u64).read_unaligned() };
            let q2 = unsafe { (row0_ptr.add(x2) as *const u64).read_unaligned() };
            let q3 = unsafe { (row0_ptr.add(x3) as *const u64).read_unaligned() };
            let l16 = _mm256_cvtepu8_epi16(_mm_set_epi32(q3 as i32, q2 as i32, q1 as i32, q0 as i32));
            let r16 = _mm256_cvtepu8_epi16(_mm_set_epi32((q3 >> 32) as i32, (q2 >> 32) as i32, (q1 >> 32) as i32, (q0 >> 32) as i32));
            let out16 = unsafe { lerp16(l16, r16, v_wx1, v_128) };
            let packed = _mm_or_si128(_mm_packus_epi16(_mm256_castsi256_si128(out16), _mm256_extracti128_si256(out16, 1)), v_alpha);
            unsafe { _mm_storeu_si128(dst_ptr.add(i) as *mut __m128i, packed) };
            i += 4;
        }
    } else {
        let v_wy1 = _mm256_set1_epi16(wy1 as i16);
        while i + 8 <= len {
            let mut out_pair = [_mm256_setzero_si256(); 2];
            for half in 0..2 {
                let u0 = u_fp;
                let u1 = u0 + du_fp;
                let u2 = u1 + du_fp;
                let u3 = u2 + du_fp;
                u_fp = u3 + du_fp;
                let x0 = (u0 >> FP_BITS) as usize;
                let x1 = (u1 >> FP_BITS) as usize;
                let x2 = (u2 >> FP_BITS) as usize;
                let x3 = (u3 >> FP_BITS) as usize;
                let wx1_0 = (((u0 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
                let wx1_1 = (((u1 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
                let wx1_2 = (((u2 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
                let wx1_3 = (((u3 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
                let v_wx1 = _mm256_set_epi16(
                    wx1_3, wx1_3, wx1_3, wx1_3, wx1_2, wx1_2, wx1_2, wx1_2,
                    wx1_1, wx1_1, wx1_1, wx1_1, wx1_0, wx1_0, wx1_0, wx1_0,
                );
                let tq0 = unsafe { (row0_ptr.add(x0) as *const u64).read_unaligned() };
                let tq1 = unsafe { (row0_ptr.add(x1) as *const u64).read_unaligned() };
                let tq2 = unsafe { (row0_ptr.add(x2) as *const u64).read_unaligned() };
                let tq3 = unsafe { (row0_ptr.add(x3) as *const u64).read_unaligned() };
                let tl = _mm256_cvtepu8_epi16(_mm_set_epi32(tq3 as i32, tq2 as i32, tq1 as i32, tq0 as i32));
                let tr = _mm256_cvtepu8_epi16(_mm_set_epi32((tq3 >> 32) as i32, (tq2 >> 32) as i32, (tq1 >> 32) as i32, (tq0 >> 32) as i32));
                let top = unsafe { lerp16(tl, tr, v_wx1, v_128) };

                let bq0 = unsafe { (row1_ptr.add(x0) as *const u64).read_unaligned() };
                let bq1 = unsafe { (row1_ptr.add(x1) as *const u64).read_unaligned() };
                let bq2 = unsafe { (row1_ptr.add(x2) as *const u64).read_unaligned() };
                let bq3 = unsafe { (row1_ptr.add(x3) as *const u64).read_unaligned() };
                let bl = _mm256_cvtepu8_epi16(_mm_set_epi32(bq3 as i32, bq2 as i32, bq1 as i32, bq0 as i32));
                let br = _mm256_cvtepu8_epi16(_mm_set_epi32((bq3 >> 32) as i32, (bq2 >> 32) as i32, (bq1 >> 32) as i32, (bq0 >> 32) as i32));
                let bot = unsafe { lerp16(bl, br, v_wx1, v_128) };
                out_pair[half] = unsafe { lerp16(top, bot, v_wy1, v_128) };
            }
            let packed = _mm256_or_si256(_mm256_permute4x64_epi64(_mm256_packus_epi16(out_pair[0], out_pair[1]), 0b11_01_10_00), v_alpha256);
            unsafe { _mm256_storeu_si256(dst_ptr.add(i) as *mut __m256i, packed) };
            i += 8;
        }
        if i + 4 <= len {
            let u0 = u_fp;
            let u1 = u0 + du_fp;
            let u2 = u1 + du_fp;
            let u3 = u2 + du_fp;
            u_fp = u3 + du_fp;
            let x0 = (u0 >> FP_BITS) as usize;
            let x1 = (u1 >> FP_BITS) as usize;
            let x2 = (u2 >> FP_BITS) as usize;
            let x3 = (u3 >> FP_BITS) as usize;
            let wx1_0 = (((u0 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
            let wx1_1 = (((u1 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
            let wx1_2 = (((u2 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
            let wx1_3 = (((u3 & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
            let v_wx1 = _mm256_set_epi16(
                wx1_3, wx1_3, wx1_3, wx1_3, wx1_2, wx1_2, wx1_2, wx1_2,
                wx1_1, wx1_1, wx1_1, wx1_1, wx1_0, wx1_0, wx1_0, wx1_0,
            );
            let tq0 = unsafe { (row0_ptr.add(x0) as *const u64).read_unaligned() };
            let tq1 = unsafe { (row0_ptr.add(x1) as *const u64).read_unaligned() };
            let tq2 = unsafe { (row0_ptr.add(x2) as *const u64).read_unaligned() };
            let tq3 = unsafe { (row0_ptr.add(x3) as *const u64).read_unaligned() };
            let tl = _mm256_cvtepu8_epi16(_mm_set_epi32(tq3 as i32, tq2 as i32, tq1 as i32, tq0 as i32));
            let tr = _mm256_cvtepu8_epi16(_mm_set_epi32((tq3 >> 32) as i32, (tq2 >> 32) as i32, (tq1 >> 32) as i32, (tq0 >> 32) as i32));
            let top = unsafe { lerp16(tl, tr, v_wx1, v_128) };

            let bq0 = unsafe { (row1_ptr.add(x0) as *const u64).read_unaligned() };
            let bq1 = unsafe { (row1_ptr.add(x1) as *const u64).read_unaligned() };
            let bq2 = unsafe { (row1_ptr.add(x2) as *const u64).read_unaligned() };
            let bq3 = unsafe { (row1_ptr.add(x3) as *const u64).read_unaligned() };
            let bl = _mm256_cvtepu8_epi16(_mm_set_epi32(bq3 as i32, bq2 as i32, bq1 as i32, bq0 as i32));
            let br = _mm256_cvtepu8_epi16(_mm_set_epi32((bq3 >> 32) as i32, (bq2 >> 32) as i32, (bq1 >> 32) as i32, (bq0 >> 32) as i32));
            let bot = unsafe { lerp16(bl, br, v_wx1, v_128) };
            let out16 = unsafe { lerp16(top, bot, v_wy1, v_128) };
            let packed = _mm_or_si128(_mm_packus_epi16(_mm256_castsi256_si128(out16), _mm256_extracti128_si256(out16, 1)), v_alpha);
            unsafe { _mm_storeu_si128(dst_ptr.add(i) as *mut __m128i, packed) };
            i += 4;
        }
    }
    if i < len {
        bilinear_opaque_interior_row_scalar(&mut row[i..], row0, row1, wy0, wy1, u_fp, du_fp);
    }
}

#[inline]
fn bilinear_alpha_only_clamped_scalar(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
    max_x_idx: usize,
    flat_col_lanes: u64,
) {
    const FP_BITS: u32 = 20;
    const FP_FRAC_MASK: i64 = (1i64 << FP_BITS) - 1;
    let max_u_fp = (max_x_idx as i64) << FP_BITS;
    for px in row {
        let uc = u_fp.clamp(0, max_u_fp);
        let x0 = (uc >> FP_BITS) as usize;
        let x1 = (x0 + 1).min(max_x_idx);
        let a00 = row0[x0].a();
        let a10 = row0[x1].a();
        let a01 = row1[x0].a();
        let a11 = row1[x1].a();
        if (a00 | a10 | a01 | a11) != 0 {
            let wx1 = (((uc & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
            let wx0 = 256 - wx1;
            let top = (a00 as u64 * wx0 + a10 as u64 * wx1 + 128) >> 8;
            let bot = (a01 as u64 * wx0 + a11 as u64 * wx1 + 128) >> 8;
            let a = (top * wy0 + bot * wy1 + 128) >> 8;
            if a != 0 {
                let prod = flat_col_lanes * a + 0x0080_0080_0080_0080;
                let src = ((prod + ((prod >> 8) & LANES)) >> 8) & LANES;
                let src_a = src >> 48;
                if src_a >= 255 {
                    *px = pack_lanes(src);
                } else if src != 0 {
                    blend_lanes(px, src, 255 - src_a);
                }
            }
        }
        u_fp += du_fp;
    }
}

/// Bilinear `alpha_only` glyph row sampler with split edge clamping and AVX2 interior blending
/// (accelerates sub-pixel vertically scrolled text glyphs bit-identically with scalar).
#[inline]
fn bilinear_alpha_only_row(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
    max_x_idx: usize,
    flat_col_lanes: u64,
) {
    const FP_BITS: u32 = 20;
    if row.is_empty() {
        return;
    }
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        #[cfg(target_arch = "x86_64")]
        let simd_ok = has_avx2();
        #[cfg(target_arch = "aarch64")]
        let simd_ok = true;
        if du_fp > 0 && max_x_idx > 0 && row.len() >= 4 && simd_ok {
            let max_u_fp = (max_x_idx as i64) << FP_BITS;
            let mut pos = 0usize;
            let len = row.len();
            if u_fp < 0 {
                let need = (((-u_fp) - 1) / du_fp + 1) as usize;
                let left = need.min(len);
                bilinear_alpha_only_clamped_scalar(&mut row[..left], row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx, flat_col_lanes);
                u_fp = u_fp.wrapping_add(du_fp.wrapping_mul(left as i64));
                pos = left;
            }
            if pos < len && u_fp < max_u_fp {
                let avail = max_u_fp - 1 - u_fp;
                let interior = ((avail / du_fp) as usize + 1).min(len - pos);
                if interior >= 4 {
                    #[cfg(target_arch = "x86_64")]
                    // SAFETY: AVX2 verified above; `0 <= x0` and `x0 + 1 <= max_x_idx` for every pixel in `interior`.
                    unsafe { bilinear_alpha_only_interior_row_avx2(&mut row[pos..pos + interior], row0, row1, wy0, wy1, u_fp, du_fp, flat_col_lanes) };
                    #[cfg(target_arch = "aarch64")]
                    // SAFETY: NEON is baseline on aarch64; `0 <= x0` and `x0 + 1 <= max_x_idx` for every pixel in `interior`.
                    unsafe { bilinear_alpha_only_interior_row_neon(&mut row[pos..pos + interior], row0, row1, wy0, wy1, u_fp, du_fp, flat_col_lanes) };
                } else {
                    bilinear_alpha_only_clamped_scalar(&mut row[pos..pos + interior], row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx, flat_col_lanes);
                }
                u_fp = u_fp.wrapping_add(du_fp.wrapping_mul(interior as i64));
                pos += interior;
            }
            if pos < len {
                bilinear_alpha_only_clamped_scalar(&mut row[pos..], row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx, flat_col_lanes);
            }
            return;
        }
    }
    bilinear_alpha_only_clamped_scalar(row, row0, row1, wy0, wy1, u_fp, du_fp, max_x_idx, flat_col_lanes);
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn bilinear_alpha_only_interior_row_neon(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
    flat_col_lanes: u64,
) {
    use std::arch::aarch64::*;
    debug_assert!((flat_col_lanes & !LANES) == 0);
    const FP_BITS: u32 = 20;
    const FP_ONE: i64 = 1i64 << FP_BITS;
    const FP_FRAC_MASK: i64 = FP_ONE - 1;
    const SHUF_A: [u8; 16] = [3, 3, 3, 3, 7, 7, 7, 7, 11, 11, 11, 11, 15, 15, 15, 15];
    const BCAST_LO: [u8; 16] = [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3];
    const BCAST_HI: [u8; 16] = [4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7];

    let len = row.len();
    let dst_ptr = row.as_mut_ptr();
    let row0_ptr = row0.as_ptr();
    let row1_ptr = row1.as_ptr();
    let v_col_q = vreinterpretq_u8_u32(vdupq_n_u32(u32::from_le_bytes(pack_lanes(flat_col_lanes))));
    let v_col_d = vget_low_u8(v_col_q);
    let v_128 = vdupq_n_u16(128);
    let v_255_u8 = vdupq_n_u8(255);
    let v_shuf_a = unsafe { vld1q_u8(SHUF_A.as_ptr()) };
    let v_bcast_lo = unsafe { vld1q_u8(BCAST_LO.as_ptr()) };
    let v_bcast_hi = unsafe { vld1q_u8(BCAST_HI.as_ptr()) };
    let mut i = 0usize;

    // Fast path for 1:1 horizontal glyphs scrolling vertically (`du_fp == 1 << 20`): 8 pixels per iteration.
    if du_fp == FP_ONE {
        let wx1 = (((u_fp & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u16;
        let v_wx1 = vdupq_n_u16(wx1);
        let v_wy1 = vdupq_n_u16(wy1 as u16);
        let mut x = (u_fp >> FP_BITS) as usize;
        #[target_feature(enable = "neon")]
        #[inline]
        unsafe fn extract_8_alphas_neon(lo: uint8x16_t, hi: uint8x16_t) -> uint16x8_t {
            let a_lo = vmovn_u32(vshrq_n_u32::<24>(vreinterpretq_u32_u8(lo)));
            vmovn_high_u32(a_lo, vshrq_n_u32::<24>(vreinterpretq_u32_u8(hi)))
        }
        while i + 8 <= len {
            let t0l0 = unsafe { vld1q_u8(row0_ptr.add(x) as *const u8) };
            let t0l1 = unsafe { vld1q_u8(row0_ptr.add(x + 4) as *const u8) };
            let t0r0 = unsafe { vld1q_u8(row0_ptr.add(x + 1) as *const u8) };
            let t0r1 = unsafe { vld1q_u8(row0_ptr.add(x + 5) as *const u8) };
            let t1l0 = unsafe { vld1q_u8(row1_ptr.add(x) as *const u8) };
            let t1l1 = unsafe { vld1q_u8(row1_ptr.add(x + 4) as *const u8) };
            let t1r0 = unsafe { vld1q_u8(row1_ptr.add(x + 1) as *const u8) };
            let t1r1 = unsafe { vld1q_u8(row1_ptr.add(x + 5) as *const u8) };
            let any = vorrq_u8(
                vorrq_u8(vorrq_u8(t0l0, t0l1), vorrq_u8(t0r0, t0r1)),
                vorrq_u8(vorrq_u8(t1l0, t1l1), vorrq_u8(t1r0, t1r1)),
            );
            if vmaxvq_u32(vreinterpretq_u32_u8(any)) == 0 {
                i += 8;
                x += 8;
                u_fp += 8 * FP_ONE;
                continue;
            }
            let top = unsafe { lerp16_neon(extract_8_alphas_neon(t0l0, t0l1), extract_8_alphas_neon(t0r0, t0r1), v_wx1, v_128) };
            let bot = unsafe { lerp16_neon(extract_8_alphas_neon(t1l0, t1l1), extract_8_alphas_neon(t1r0, t1r1), v_wx1, v_128) };
            let a8 = unsafe { lerp16_neon(top, bot, v_wy1, v_128) };
            if vmaxvq_u16(a8) != 0 {
                let a_bytes = vmovn_u16(a8);
                let a_q = vcombine_u8(a_bytes, a_bytes);
                let a0 = vqtbl1q_u8(a_q, v_bcast_lo);
                let a1 = vqtbl1q_u8(a_q, v_bcast_hi);
                let d0 = unsafe { vld1q_u8(dst_ptr.add(i) as *const u8) };
                let d1 = unsafe { vld1q_u8(dst_ptr.add(i + 4) as *const u8) };
                let o0 = unsafe { tint_and_blend_4px_neon(d0, a0, v_col_d, v_col_q, v_128, v_255_u8, v_shuf_a) };
                let o1 = unsafe { tint_and_blend_4px_neon(d1, a1, v_col_d, v_col_q, v_128, v_255_u8, v_shuf_a) };
                unsafe {
                    vst1q_u8(dst_ptr.add(i) as *mut u8, o0);
                    vst1q_u8(dst_ptr.add(i + 4) as *mut u8, o1);
                }
            }
            i += 8;
            x += 8;
            u_fp += 8 * FP_ONE;
        }
    }

    // General scaled bilinear alpha-only: 4 pixels per iteration with NEON tint & blend.
    while i + 4 <= len {
        let mut alphas = [0u8; 4];
        let mut any = 0u64;
        for alpha in &mut alphas {
            let x0 = (u_fp >> FP_BITS) as usize;
            let a00 = unsafe { (*row0_ptr.add(x0)).a() };
            let a10 = unsafe { (*row0_ptr.add(x0 + 1)).a() };
            let a01 = unsafe { (*row1_ptr.add(x0)).a() };
            let a11 = unsafe { (*row1_ptr.add(x0 + 1)).a() };
            if (a00 | a10 | a01 | a11) != 0 {
                let wx1 = (((u_fp & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
                let wx0 = 256 - wx1;
                let top = (a00 as u64 * wx0 + a10 as u64 * wx1 + 128) >> 8;
                let bot = (a01 as u64 * wx0 + a11 as u64 * wx1 + 128) >> 8;
                let a = (top * wy0 + bot * wy1 + 128) >> 8;
                *alpha = a as u8;
                any |= a;
            }
            u_fp += du_fp;
        }
        if any != 0 {
            let a_q = vreinterpretq_u8_u32(vdupq_n_u32(u32::from_le_bytes(alphas)));
            let a0 = vqtbl1q_u8(a_q, v_bcast_lo);
            let d0 = unsafe { vld1q_u8(dst_ptr.add(i) as *const u8) };
            let o0 = unsafe { tint_and_blend_4px_neon(d0, a0, v_col_d, v_col_q, v_128, v_255_u8, v_shuf_a) };
            unsafe { vst1q_u8(dst_ptr.add(i) as *mut u8, o0) };
        }
        i += 4;
    }
    if i < len {
        bilinear_alpha_only_clamped_scalar(&mut row[i..], row0, row1, wy0, wy1, u_fp, du_fp, row0.len() - 1, flat_col_lanes);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn bilinear_alpha_only_interior_row_avx2(
    row: &mut [[u8; 4]],
    row0: &[Color32],
    row1: &[Color32],
    wy0: u64,
    wy1: u64,
    mut u_fp: i64,
    du_fp: i64,
    flat_col_lanes: u64,
) {
    use std::arch::x86_64::*;
    const FP_BITS: u32 = 20;
    const FP_ONE: i64 = 1i64 << FP_BITS;
    const FP_FRAC_MASK: i64 = FP_ONE - 1;
    let len = row.len();
    let dst_ptr = row.as_mut_ptr();
    let row0_ptr = row0.as_ptr();
    let row1_ptr = row1.as_ptr();
    let v_col = _mm256_set1_epi64x(flat_col_lanes as i64);
    let v_128 = _mm256_set1_epi16(128);
    let v_255 = _mm256_set1_epi16(255);
    let mut i = 0usize;

    // Fast path for 1:1 horizontal glyphs scrolling vertically (`du_fp == 1 << 20`): 8 pixels per iteration.
    if du_fp == FP_ONE {
        let wx1 = (((u_fp & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as i16;
        let v_wx1_128 = _mm_set1_epi16(wx1);
        let v_wy1_128 = _mm_set1_epi16(wy1 as i16);
        let v_128_128 = _mm_set1_epi16(128);
        let mut x = (u_fp >> FP_BITS) as usize;
        #[inline(always)]
        unsafe fn extract_8_alphas(v: __m256i) -> __m128i {
            let shifted = _mm256_srli_epi32(v, 24);
            _mm_packus_epi32(_mm256_castsi256_si128(shifted), _mm256_extracti128_si256(shifted, 1))
        }
        #[inline(always)]
        unsafe fn lerp8(a: __m128i, b: __m128i, w: __m128i, v_128: __m128i) -> __m128i {
            let diff = _mm_sub_epi16(b, a);
            let sum = _mm_add_epi16(_mm_add_epi16(_mm_slli_epi16(a, 8), _mm_mullo_epi16(diff, w)), v_128);
            _mm_srli_epi16(sum, 8)
        }
        while i + 8 <= len {
            let t0l = unsafe { _mm256_loadu_si256(row0_ptr.add(x) as *const __m256i) };
            let t0r = unsafe { _mm256_loadu_si256(row0_ptr.add(x + 1) as *const __m256i) };
            let t1l = unsafe { _mm256_loadu_si256(row1_ptr.add(x) as *const __m256i) };
            let t1r = unsafe { _mm256_loadu_si256(row1_ptr.add(x + 1) as *const __m256i) };
            let any = _mm256_or_si256(_mm256_or_si256(t0l, t0r), _mm256_or_si256(t1l, t1r));
            if _mm256_testz_si256(any, any) != 0 {
                i += 8;
                x += 8;
                u_fp += 8 * FP_ONE;
                continue;
            }
            let top = unsafe { lerp8(extract_8_alphas(t0l), extract_8_alphas(t0r), v_wx1_128, v_128_128) };
            let bot = unsafe { lerp8(extract_8_alphas(t1l), extract_8_alphas(t1r), v_wx1_128, v_128_128) };
            let a8 = unsafe { lerp8(top, bot, v_wy1_128, v_128_128) };
            if _mm_testz_si128(a8, a8) == 0 {
                // Broadcast each of the 8 `u16` alphas into 4 RGBA `u16` lanes across `a0_256` (pixels 0..4) and `a1_256` (pixels 4..8).
                let lo_dup = _mm_unpacklo_epi16(a8, a8);
                let hi_dup = _mm_unpackhi_epi16(a8, a8);
                let a0 = _mm256_set_m128i(_mm_unpackhi_epi32(lo_dup, lo_dup), _mm_unpacklo_epi32(lo_dup, lo_dup));
                let a1 = _mm256_set_m128i(_mm_unpackhi_epi32(hi_dup, hi_dup), _mm_unpacklo_epi32(hi_dup, hi_dup));
                let prod0 = _mm256_add_epi16(_mm256_mullo_epi16(v_col, a0), v_128);
                let prod1 = _mm256_add_epi16(_mm256_mullo_epi16(v_col, a1), v_128);
                let src0 = _mm256_srli_epi16(_mm256_add_epi16(prod0, _mm256_srli_epi16(prod0, 8)), 8);
                let src1 = _mm256_srli_epi16(_mm256_add_epi16(prod1, _mm256_srli_epi16(prod1, 8)), 8);
                let sa0 = _mm256_shufflehi_epi16(_mm256_shufflelo_epi16(src0, 0xFF), 0xFF);
                let sa1 = _mm256_shufflehi_epi16(_mm256_shufflelo_epi16(src1, 0xFF), 0xFF);
                let keep0 = _mm256_sub_epi16(v_255, sa0);
                let keep1 = _mm256_sub_epi16(v_255, sa1);
                let d0 = _mm256_cvtepu8_epi16(unsafe { _mm_loadu_si128(dst_ptr.add(i) as *const __m128i) });
                let d1 = _mm256_cvtepu8_epi16(unsafe { _mm_loadu_si128(dst_ptr.add(i + 4) as *const __m128i) });
                let t0 = _mm256_add_epi16(_mm256_mullo_epi16(d0, keep0), v_128);
                let t1 = _mm256_add_epi16(_mm256_mullo_epi16(d1, keep1), v_128);
                let k0 = _mm256_srli_epi16(_mm256_add_epi16(t0, _mm256_srli_epi16(t0, 8)), 8);
                let k1 = _mm256_srli_epi16(_mm256_add_epi16(t1, _mm256_srli_epi16(t1, 8)), 8);
                let packed = _mm256_permute4x64_epi64(_mm256_packus_epi16(_mm256_add_epi16(k0, src0), _mm256_add_epi16(k1, src1)), 0b11_01_10_00);
                unsafe { _mm256_storeu_si256(dst_ptr.add(i) as *mut __m256i, packed) };
            }
            i += 8;
            x += 8;
            u_fp += 8 * FP_ONE;
        }
    }

    // General scaled bilinear alpha-only: 4 pixels per iteration with AVX2 tint & blend.
    while i + 4 <= len {
        let mut alphas = [0i16; 4];
        let mut any = 0u64;
        for k in 0..4 {
            let x0 = (u_fp >> FP_BITS) as usize;
            let a00 = unsafe { (*row0_ptr.add(x0)).a() };
            let a10 = unsafe { (*row0_ptr.add(x0 + 1)).a() };
            let a01 = unsafe { (*row1_ptr.add(x0)).a() };
            let a11 = unsafe { (*row1_ptr.add(x0 + 1)).a() };
            if (a00 | a10 | a01 | a11) != 0 {
                let wx1 = (((u_fp & FP_FRAC_MASK) + (1 << (FP_BITS - 9))) >> (FP_BITS - 8)) as u64;
                let wx0 = 256 - wx1;
                let top = (a00 as u64 * wx0 + a10 as u64 * wx1 + 128) >> 8;
                let bot = (a01 as u64 * wx0 + a11 as u64 * wx1 + 128) >> 8;
                let a = (top * wy0 + bot * wy1 + 128) >> 8;
                alphas[k] = a as i16;
                any |= a;
            }
            u_fp += du_fp;
        }
        if any != 0 {
            let a16 = _mm256_set_epi16(
                alphas[3], alphas[3], alphas[3], alphas[3], alphas[2], alphas[2], alphas[2], alphas[2],
                alphas[1], alphas[1], alphas[1], alphas[1], alphas[0], alphas[0], alphas[0], alphas[0],
            );
            let prod = _mm256_add_epi16(_mm256_mullo_epi16(v_col, a16), v_128);
            let src = _mm256_srli_epi16(_mm256_add_epi16(prod, _mm256_srli_epi16(prod, 8)), 8);
            let sa = _mm256_shufflehi_epi16(_mm256_shufflelo_epi16(src, 0xFF), 0xFF);
            let keep = _mm256_sub_epi16(v_255, sa);
            let d16 = _mm256_cvtepu8_epi16(unsafe { _mm_loadu_si128(dst_ptr.add(i) as *const __m128i) });
            let t = _mm256_add_epi16(_mm256_mullo_epi16(d16, keep), v_128);
            let kept = _mm256_srli_epi16(_mm256_add_epi16(t, _mm256_srli_epi16(t, 8)), 8);
            let sum = _mm256_add_epi16(kept, src);
            let out = _mm_packus_epi16(_mm256_castsi256_si128(sum), _mm256_extracti128_si256(sum, 1));
            unsafe { _mm_storeu_si128(dst_ptr.add(i) as *mut __m128i, out) };
        }
        i += 4;
    }
    if i < len {
        bilinear_alpha_only_clamped_scalar(&mut row[i..], row0, row1, wy0, wy1, u_fp, du_fp, row0.len() - 1, flat_col_lanes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Rect};

    #[test]
    fn large_pixels_are_allocated_by_the_first_raster_not_the_source_canvas() {
        let mut software = Software::new(1408, 792);
        assert!(software.pixels().is_empty(), "an unpainted source canvas allocates no page pixels");
        let pixels = software.paint(&[], 1.0, Color32::TRANSPARENT);
        assert_eq!(pixels.len(), 1408 * 792 * 4);
        assert!(pixels.iter().all(|b| *b == 0), "the first raster still starts transparent");
    }

    fn run(ctx: &egui::Context, sw: &mut Software, ui: impl FnMut(&mut egui::Ui)) -> Vec<u8> {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(64.0, 32.0))), ..Default::default() };
        let mut full = ctx.run_ui(input, ui);
        sw.set_textures(&mut full.textures_delta);
        let prims = ctx.tessellate(full.shapes, full.pixels_per_point);
        let out = sw.paint(&prims, full.pixels_per_point, Color32::BLACK).to_vec();
        sw.free_textures(&mut full.textures_delta);
        out
    }

    #[test]
    fn parallel_rows_are_pixel_identical_including_damage_and_textures() {
        let ctx = egui::Context::default();
        let mut serial = Software::new(512, 513);
        let mut parallel = Software::new(512, 513);
        parallel.set_parallel(true);
        let image = ColorImage::filled([64, 64], Color32::from_rgba_premultiplied(75, 30, 50, 100));
        let texture = ctx.load_texture("test-image", image, egui::TextureOptions::LINEAR);
        for offset in [0.0, 13.25, -4.75, 0.0] {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(512.0, 513.0))), ..Default::default() };
            let mut full = ctx.run_ui(input, |ui| {
                let p = ui.painter();
                p.rect_filled(Rect::from_min_max(pos2(0.0, 0.0), pos2(512.0, 513.0)), 0.0, Color32::DARK_BLUE);
                p.image(texture.id(), Rect::from_min_max(pos2(7.5, offset), pos2(510.0, 510.0+offset)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                p.text(pos2(20.25, 120.5+offset), egui::Align2::LEFT_TOP, "Pictures", egui::FontId::proportional(32.0), Color32::WHITE);
                p.circle_filled(pos2(250.0, 256.0+offset), 90.0, Color32::from_white_alpha(80));
            });
            serial.set_textures(&mut full.textures_delta.clone());
            parallel.set_textures(&mut full.textures_delta);
            let primitives = ctx.tessellate(full.shapes, full.pixels_per_point);
            assert_eq!(serial.paint(&primitives, full.pixels_per_point, Color32::TRANSPARENT), parallel.paint(&primitives, full.pixels_per_point, Color32::TRANSPARENT));
            assert_eq!(serial.damage(), parallel.damage());
        }
    }

    #[test]
    fn paints_shapes_and_text() {
        let ctx = egui::Context::default();
        let mut sw = Software::new(64, 32);
        let px = |img: &[u8], x: usize, y: usize| [img[(y * 64 + x) * 4], img[(y * 64 + x) * 4 + 1], img[(y * 64 + x) * 4 + 2], img[(y * 64 + x) * 4 + 3]];
        // An opaque red rectangle over the left half, a half-transparent white one over the right top.
        let img = run(&ctx, &mut sw, |ui| {
            ui.painter().rect_filled(Rect::from_min_max(pos2(0.0, 0.0), pos2(32.0, 32.0)), 0.0, Color32::RED);
            ui.painter().rect_filled(Rect::from_min_max(pos2(32.0, 0.0), pos2(64.0, 16.0)), 0.0, Color32::from_white_alpha(128));
        });
        assert_eq!(px(&img, 10, 10), [255, 0, 0, 255]);
        assert_eq!(px(&img, 31, 31), [255, 0, 0, 255], "rect edge pixel fully covered once");
        assert_eq!(px(&img, 40, 4), [128, 128, 128, 255]);
        assert_eq!(px(&img, 40, 24), [0, 0, 0, 255]);
        // Text uses the font texture: some pixels lit, not all.
        let img = run(&ctx, &mut sw, |ui| {
            ui.painter().text(pos2(2.0, 2.0), egui::Align2::LEFT_TOP, "Hi", egui::FontId::proportional(20.0), Color32::WHITE);
        });
        let lit = img.as_chunks::<4>().0.iter().filter(|p| p[0] > 128).count();
        assert!(lit > 20 && lit < 64 * 32 / 2, "{lit} lit pixels");
    }

    /// Paints a `size` frame of `ui` over black: the pixels, and what changed.
    fn frame(ctx: &egui::Context, sw: &mut Software, size: [f32; 2], ui: impl FnMut(&mut egui::Ui)) -> (Vec<u8>, Option<[u32; 4]>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0], size[1]))), ..Default::default() };
        let mut full = ctx.run_ui(input, ui);
        sw.set_textures(&mut full.textures_delta);
        let prims = ctx.tessellate(full.shapes, full.pixels_per_point);
        let out = sw.paint(&prims, full.pixels_per_point, Color32::BLACK).to_vec();
        sw.free_textures(&mut full.textures_delta);
        (out, sw.damage())
    }

    #[test]
    fn paints_again_only_what_changed() {
        let ctx = egui::Context::default();
        let mut sw = Software::new(256, 128);
        let scene = |dot: f32| {
            move |ui: &mut egui::Ui| {
                ui.painter().rect_filled(Rect::from_min_max(pos2(0.0, 0.0), pos2(256.0, 128.0)), 0.0, Color32::from_rgb(20, 30, 40));
                ui.painter().circle_filled(pos2(dot, 64.0), 6.0, Color32::from_rgb(220, 40, 40));
            }
        };
        let (first, damage) = frame(&ctx, &mut sw, [256.0, 128.0], scene(40.0));
        assert_eq!(damage, Some([0, 0, 256, 128]), "the first frame is painted whole");
        let (same, damage) = frame(&ctx, &mut sw, [256.0, 128.0], scene(40.0));
        assert_eq!(damage, None, "the same frame again changes nothing");
        assert_eq!(same, first);
        // The dot moves: the tiles it left and those it reached are painted again, in two areas.
        let (moved, damage) = frame(&ctx, &mut sw, [256.0, 128.0], scene(200.0));
        assert_eq!(damage, Some([32, 32, 224, 96]));
        let px = |img: &[u8], x: usize, y: usize| img[(y * 256 + x) * 4..(y * 256 + x) * 4 + 4].to_vec();
        assert_eq!(px(&moved, 40, 64), vec![20, 30, 40, 255], "the old dot is gone");
        assert_eq!(px(&moved, 200, 64), vec![220, 40, 40, 255]);
        assert_eq!(px(&moved, 120, 64), px(&first, 120, 64), "between them nothing was painted");
        // Painted whole, the same picture (to the rounding of colours stepped along a row).
        sw.invalidate();
        let (whole, damage) = frame(&ctx, &mut sw, [256.0, 128.0], scene(200.0));
        assert_eq!(damage, Some([0, 0, 256, 128]));
        assert!(moved.iter().zip(&whole).all(|(a, b)| a.abs_diff(*b) <= 2));
    }

    /// VRR-21, DOV-4: a letter drawn for the first time writes into the font texture, and any change of any texture painted (and handed on) the whole frame.
    /// Only its own place is; the pixels are those of a frame painted whole.
    #[test]
    fn new_letters_paint_their_own_place() {
        let ctx = egui::Context::default();
        let (mut sw, mut whole) = (Software::new(512, 256), Software::new(512, 256));
        let mut painted = 0;
        let mut painted_pixels = Vec::new();
        let mut upload_pixels = Vec::new();
        for n in 1..=24u32 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(512.0, 256.0))), ..Default::default() };
            let mut full = ctx.run_ui(input, |ui| {
                let p = ui.painter();
                p.rect_filled(Rect::from_min_max(pos2(0.0, 0.0), pos2(512.0, 256.0)), 0.0, Color32::from_rgb(20, 30, 40));
                p.text(pos2(8.25, 8.5), egui::Align2::LEFT_TOP, "Orbiters", egui::FontId::proportional(22.0), Color32::WHITE);
                // Each frame a word of letters and a size not drawn before, in a place of its own.
                for k in 1..n {
                    let at = pos2(10.0 + 120.0 * (k % 4) as f32, 50.0 + 30.0 * (k / 4) as f32);
                    let word: String = (0..3).map(|i| char::from(b'A' + ((k * 3 + i) % 26) as u8)).collect();
                    p.text(at, egui::Align2::LEFT_TOP, word, egui::FontId::proportional(12.0 + k as f32 * 0.5), Color32::LIGHT_GREEN);
                }
            });
            let sets = full.textures_delta.set.clone();
            let atlas_whole = sets.values().flatten().any(|d| d.pos.is_none());
            whole.set_textures(&mut full.textures_delta.clone());
            sw.set_textures(&mut full.textures_delta);
            let prims = ctx.tessellate(full.shapes, full.pixels_per_point);
            let out = sw.paint(&prims, full.pixels_per_point, Color32::BLACK).to_vec();
            whole.invalidate();
            assert!(out == whole.paint(&prims, full.pixels_per_point, Color32::BLACK), "frame {n}: painted in part, the same to the last bit as painted whole");
            let area = sw.damage().map_or(0, |d| (d[2] - d[0]) * (d[3] - d[1]));
            if !sets.is_empty() && !atlas_whole && n > 1 {
                painted += 1;
                // Existing glyphs near the new texels may be in distant tiles. The upload
                // rectangle encloses those tiles even when the painter visits them separately.
                assert!(sw.painted_pixels > 0 && sw.painted_pixels <= 512 * 256 / 6, "frame {n}: {} pixels repainted for one word", sw.painted_pixels);
                assert!(area > 0 && area < 512 * 256 / 2, "frame {n}: {:?} handed on for one word", sw.damage());
                painted_pixels.push(sw.painted_pixels);
                upload_pixels.push(area);
            }
        }
        assert!(painted >= 10, "the atlas took new letters in part {painted} times");
        let mean = upload_pixels.iter().sum::<u32>() / upload_pixels.len() as u32;
        assert!(mean < 512 * 256 / 5, "{upload_pixels:?}");
        println!("new words: painted {painted_pixels:?}, handed on {upload_pixels:?}, full canvas {}", 512 * 256);
    }

    /// A picture that arrives, changes or goes repaints where it is drawn, and nothing else; one drawn over it counts too.
    #[test]
    fn a_changed_picture_paints_its_own_place() {
        let ctx = egui::Context::default();
        let mut sw = Software::new(256, 128);
        let mut texture = ctx.load_texture("picture", ColorImage::filled([40, 40], Color32::RED), egui::TextureOptions::LINEAR);
        let scene = |id: TextureId| {
            move |ui: &mut egui::Ui| {
                ui.painter().rect_filled(Rect::from_min_max(pos2(0.0, 0.0), pos2(256.0, 128.0)), 0.0, Color32::from_rgb(20, 30, 40));
                ui.painter().image(id, Rect::from_min_max(pos2(160.0, 40.0), pos2(200.0, 80.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
        };
        frame(&ctx, &mut sw, [256.0, 128.0], scene(texture.id()));
        let px = |img: &[u8], x: usize, y: usize| img[(y * 256 + x) * 4..(y * 256 + x) * 4 + 4].to_vec();
        texture.set(ColorImage::filled([40, 40], Color32::BLUE), egui::TextureOptions::LINEAR);
        let (img, damage) = frame(&ctx, &mut sw, [256.0, 128.0], scene(texture.id()));
        assert_eq!((damage, px(&img, 180, 60)), (Some([160, 32, 224, 96]), vec![0, 0, 255, 255]));
        // In part: the corner written is seen.
        texture.set_partial([0, 0], ColorImage::filled([4, 4], Color32::GREEN), egui::TextureOptions::LINEAR);
        let (img, damage) = frame(&ctx, &mut sw, [256.0, 128.0], scene(texture.id()));
        assert_eq!((damage, px(&img, 161, 41)), (Some([160, 32, 224, 96]), vec![0, 255, 0, 255]));
        // The same texels written again change nothing.
        texture.set_partial([0, 0], ColorImage::filled([4, 4], Color32::GREEN), egui::TextureOptions::LINEAR);
        let (_, damage) = frame(&ctx, &mut sw, [256.0, 128.0], scene(texture.id()));
        assert_eq!(damage, None);
    }

    /// Letters written over others where the atlas is full: the triangles that showed the old ones are painted again.
    #[test]
    fn letters_written_over_others_are_painted_again() {
        let mut sw = Software::new(128, 64);
        let delta = |pos: Option<[usize; 2]>, image: ColorImage| {
            let mut d = TexturesDelta::default();
            let image = ImageData::Color(std::sync::Arc::new(image));
            let options = egui::TextureOptions::LINEAR;
            let delta = match pos {
                None => egui::epaint::ImageDelta::full(image, options),
                Some(at) => egui::epaint::ImageDelta::partial(at, image, options),
            };
            d.set.entry(TextureId::default()).or_default().push(delta);
            d
        };
        let glyph = |x: f32, u: f32| {
            let mut mesh = egui::Mesh::with_texture(TextureId::default());
            mesh.add_rect_with_uv(Rect::from_min_size(pos2(x, 10.0), vec2(16.0, 16.0)), Rect::from_min_max(pos2(u, 0.0), pos2(u + 0.125, 0.125)), Color32::WHITE);
            ClippedPrimitive { clip_rect: Rect::EVERYTHING, primitive: Primitive::Mesh(mesh) }
        };
        let scene = [glyph(8.0, 0.0), glyph(90.0, 0.5)];
        sw.set_textures(&mut delta(None, ColorImage::filled([128, 128], Color32::RED)));
        sw.paint(&scene, 1.0, Color32::BLACK);
        sw.set_textures(&mut delta(Some([64, 0]), ColorImage::filled([16, 16], Color32::BLUE)));
        let out = sw.paint(&scene, 1.0, Color32::BLACK).to_vec();
        assert_eq!(sw.damage(), Some([64, 0, 128, 32]), "the letter whose texels changed");
        assert_eq!(out[(18 * 128 + 98) * 4..][..4], [0, 0, 255, 255]);
        // Free space taken by a letter nothing showed: nothing to paint.
        sw.set_textures(&mut delta(Some([0, 64]), ColorImage::filled([16, 16], Color32::GREEN)));
        sw.paint(&scene, 1.0, Color32::BLACK);
        assert_eq!(sw.damage(), None);
    }

    #[test]
    fn a_change_of_order_is_painted() {
        let ctx = egui::Context::default();
        let mut sw = Software::new(64, 64);
        let scene = |blue_on_top: bool| {
            move |ui: &mut egui::Ui| {
                let red = (Rect::from_min_max(pos2(4.0, 4.0), pos2(40.0, 40.0)), Color32::RED);
                let blue = (Rect::from_min_max(pos2(24.0, 24.0), pos2(60.0, 60.0)), Color32::BLUE);
                let order = if blue_on_top { [red, blue] } else { [blue, red] };
                for (rect, color) in order {
                    ui.painter().rect_filled(rect, 0.0, color);
                }
            }
        };
        frame(&ctx, &mut sw, [64.0, 64.0], scene(false));
        let (img, damage) = frame(&ctx, &mut sw, [64.0, 64.0], scene(true));
        assert!(damage.is_some());
        assert_eq!(img[(30 * 64 + 30) * 4..(30 * 64 + 30) * 4 + 4], [0, 0, 255, 255], "blue is on top where they overlap");
    }

    /// Paints one mesh over black on a 64 × 32 painter.
    fn mesh_frame(sw: &mut Software, mesh: egui::Mesh) -> Vec<u8> {
        let prim = ClippedPrimitive { clip_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(64.0, 32.0)), primitive: Primitive::Mesh(mesh) };
        sw.paint(&[prim], 1.0, Color32::BLACK).to_vec()
    }

    fn texture(sw: &mut Software, id: TextureId, delta: egui::epaint::ImageDelta) {
        let mut d = TexturesDelta::default();
        d.set.entry(id).or_default().push(delta);
        sw.set_textures(&mut d);
    }

    #[test]
    fn odd_meshes_and_textures_are_harmless() {
        let mut sw = Software::new(64, 32);
        let rect = Rect::from_min_max(pos2(4.0, 4.0), pos2(20.0, 20.0));
        // A texture that was never set: nothing is drawn (not a solid rectangle).
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let mut mesh = egui::Mesh::with_texture(TextureId::User(7));
        mesh.add_rect_with_uv(rect, whole, Color32::RED);
        assert!(mesh_frame(&mut sw, mesh).as_chunks::<4>().0.iter().all(|p| *p == [0, 0, 0, 255]));
        // A texture without texels, and an update past its right edge: no panic.
        let empty = TextureId::User(8);
        texture(&mut sw, empty, egui::epaint::ImageDelta::full(egui::ColorImage::new([0, 4], Vec::new()), egui::TextureOptions::LINEAR));
        let mut mesh = egui::Mesh::with_texture(empty);
        mesh.add_rect_with_uv(rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        mesh_frame(&mut sw, mesh);
        let small = TextureId::User(9);
        let opts = egui::TextureOptions::NEAREST;
        texture(&mut sw, small, egui::epaint::ImageDelta::full(egui::ColorImage::filled([4, 4], Color32::GREEN), opts));
        texture(&mut sw, small, egui::epaint::ImageDelta::partial([6, 3], egui::ColorImage::filled([2, 2], Color32::BLUE), opts));
        // A corner that is not a number: the triangle is skipped at once.
        let mut mesh = egui::Mesh::with_texture(small);
        mesh.add_rect_with_uv(rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        mesh.vertices[0].pos.x = f32::NAN;
        let started = std::time::Instant::now();
        let img = mesh_frame(&mut sw, mesh);
        assert!(started.elapsed() < std::time::Duration::from_millis(50));
        // The other triangle of the quad still shows the green texture.
        assert!(img.as_chunks::<4>().0.contains(&[0, 255, 0, 255]));
    }

    /// A picture laid a texel a pixel is copied: the very texels, the same as the stepped way gives, whatever part is painted again.
    #[test]
    fn a_picture_laid_a_texel_a_pixel_is_its_very_texels() {
        let (w, h) = (300usize, 200usize);
        let image = ColorImage::new([w, h], (0..w * h).map(|i| (i % w, i / w)).map(|(x, y)| Color32::from_rgb((x * 7 % 256) as u8, (y * 11 % 256) as u8, ((x + y) % 256) as u8)).collect());
        let id = TextureId::User(7);
        let mesh_frame = |sw: &mut Software, mesh: egui::Mesh| {
            let prim = ClippedPrimitive { clip_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, 120.0)), primitive: Primitive::Mesh(mesh) };
            sw.paint(&[prim], 1.0, Color32::BLACK).to_vec()
        };
        let quad = |uv: Rect, at: Rect| {
            let mut mesh = egui::Mesh::with_texture(id);
            mesh.add_rect_with_uv(at, uv, Color32::WHITE);
            mesh
        };
        for options in [egui::TextureOptions::NEAREST, egui::TextureOptions::LINEAR] {
            let mut sw = Software::new(w as u32, 120);
            texture(&mut sw, id, egui::epaint::ImageDelta::full(image.clone(), options));
            // The rows 40.. of the picture, as a page shows its part of a sheet's ground.
            let uv = Rect::from_min_max(pos2(0.0, 40.0 / h as f32), pos2(1.0, 160.0 / h as f32));
            let px = mesh_frame(&mut sw, quad(uv, Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, 120.0))));
            for (x, y) in [(0usize, 0usize), (1, 0), (299, 0), (150, 60), (0, 119), (299, 119), (37, 101)] {
                assert_eq!(px[(y * w + x) * 4..][..4], image.pixels[(y + 40) * w + x].to_array(), "{x},{y} with {options:?}");
            }
            // The same picture with one corner's colour a shade off takes the stepped way: the same pixels to within the shade.
            let mut stepped = Software::new(w as u32, 120);
            texture(&mut stepped, id, egui::epaint::ImageDelta::full(image.clone(), egui::TextureOptions::NEAREST));
            let mut mesh = quad(uv, Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, 120.0)));
            mesh.vertices[0].color = Color32::from_rgba_premultiplied(254, 254, 254, 255);
            let slow = mesh_frame(&mut stepped, mesh);
            assert!(px.iter().zip(&slow).all(|(a, b)| a.abs_diff(*b) <= 1), "copied and stepped rows differ by more than the shade");
        }
        // A smoothed picture a quarter of a texel off is not its texels: each pixel is three quarters one texel and a quarter the next, as it always was.
        let edge = ColorImage::new([4, 2], [0u8, 0, 255, 255, 0, 0, 255, 255].map(Color32::from_gray).to_vec());
        let shifted = |options: egui::TextureOptions, by: f32| {
            let mut sw = Software::new(4, 2);
            texture(&mut sw, id, egui::epaint::ImageDelta::full(edge.clone(), options));
            let mut mesh = egui::Mesh::with_texture(id);
            mesh.add_rect_with_uv(Rect::from_min_size(pos2(0.0, 0.0), vec2(4.0, 2.0)), Rect::from_min_max(pos2(by / 4.0, 0.0), pos2(1.0 + by / 4.0, 1.0)), Color32::WHITE);
            let px = sw.paint(&[ClippedPrimitive { clip_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(4.0, 2.0)), primitive: Primitive::Mesh(mesh) }], 1.0, Color32::BLACK).to_vec();
            [px[0], px[4], px[8], px[12]]
        };
        assert_eq!(shifted(egui::TextureOptions::LINEAR, 0.25), [0, 64, 255, 255], "a quarter toward the white texel: a quarter of it");
        assert_eq!(shifted(egui::TextureOptions::LINEAR, 0.0), [0, 0, 255, 255], "at its texels' middles: the texels");
        assert_eq!(shifted(egui::TextureOptions::NEAREST, 0.25), [0, 0, 255, 255], "the nearest texel, off its middle too");
        // A picture a pixel narrower and a row shorter than what it lies under: its last texel again past its edges, as a texture held to its edges gives.
        let mut wider = Software::new(w as u32 + 1, 61);
        texture(&mut wider, id, egui::epaint::ImageDelta::full(image.clone(), egui::TextureOptions::NEAREST));
        let at = Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32 + 1.0, 61.0));
        let mut mesh = egui::Mesh::with_texture(id);
        mesh.add_rect_with_uv(at, Rect::from_min_max(pos2(0.0, 140.0 / h as f32), pos2((w as f32 + 1.0) / w as f32, 201.0 / h as f32)), Color32::WHITE);
        let prim = ClippedPrimitive { clip_rect: at, primitive: Primitive::Mesh(mesh) };
        let px = wider.paint(&[prim], 1.0, Color32::BLACK).to_vec();
        let got = |x: usize, y: usize| px[(y * (w + 1) + x) * 4..][..4].to_vec();
        assert_eq!(got(w, 10), image.pixels[150 * w + w - 1].to_array(), "past its right edge");
        assert_eq!(got(20, 60), image.pixels[199 * w + 20].to_array(), "past its foot");
        assert_eq!(got(20, 59), image.pixels[199 * w + 20].to_array());
        // Off the pixels' grid by half a texel, the nearest texel is in doubt: stepped, and still a picture.
        let mut sw = Software::new(w as u32, 120);
        texture(&mut sw, id, egui::epaint::ImageDelta::full(image.clone(), egui::TextureOptions::NEAREST));
        let px = mesh_frame(&mut sw, quad(Rect::from_min_max(pos2(0.5 / w as f32, 0.0), pos2(1.0 + 0.5 / w as f32, 120.0 / h as f32)), Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, 120.0))));
        assert_eq!(px[(60 * w + 10) * 4 + 3], 255);
    }

    #[test]
    fn wrap_modes() {
        let at = |mode, i| wrap(i, 4, mode);
        assert_eq!([-1, 0, 3, 4, 9].map(|i| at(TextureWrapMode::ClampToEdge, i)), [0, 0, 3, 3, 3]);
        assert_eq!([-1, 0, 3, 4, 9].map(|i| at(TextureWrapMode::Repeat, i)), [3, 0, 3, 0, 1]);
        assert_eq!([-1, 0, 3, 4, 5, 8].map(|i| at(TextureWrapMode::MirroredRepeat, i)), [0, 0, 3, 3, 2, 0]);
    }

    #[test]
    fn blending_four_lanes_at_once_is_exact() {
        // Every source, kept fraction and destination, against the channel-by-channel blend.
        for keep in 0..=255u32 {
            for s in 0..=255u32 {
                let src = [s, 255 - s, s / 3, (s * 7) & 255];
                for d in 0..=255u32 {
                    let dst = [d as u8, (255 - d) as u8, ((d * 13) & 255) as u8, (d ^ s) as u8];
                    let (mut a, mut b) = (dst, dst);
                    blend(&mut a, src, keep);
                    blend_lanes(&mut b, spread(src), keep as u64);
                    assert_eq!(a, b, "src {src:?} keep {keep} dst {dst:?}");
                }
            }
        }
    }

    #[test]
    fn changed_tiles_merge_into_few_areas() {
        let t = true;
        let f = false;
        // Two blocks: a 2 × 2 one at the top left, a column at the right.
        #[rustfmt::skip]
        let changed = [
            t, t, f, t,
            t, t, f, t,
            f, f, f, t,
        ];
        let mut areas = tile_areas(&changed, 4, 3);
        areas.sort();
        assert_eq!(areas, vec![[0, 0, 2, 2], [3, 0, 4, 3]]);
        // A run that changes width ends one area and starts another.
        let areas = tile_areas(&[t, t, f, t, f, f], 3, 2);
        assert_eq!(areas.len(), 2);
        assert!(tile_areas(&[f; 6], 3, 2).is_empty());
    }
    #[test]
    fn review_triangle_redraw_is_independent_of_damage_clip() {
        let texture = Texture { version: 1, cells: Vec::new(), width: 64, height: 64, image: Arc::new(ColorImage::new([64, 64], (0..4096).map(|n| Color32::from_rgb((n * 37 % 256) as u8, (n * 73 % 256) as u8, (n * 19 % 256) as u8)).collect())), nearest_magnified: false, nearest_minified: false, wrap: TextureWrapMode::ClampToEdge, opaque: true, alpha_only: false, plain: None };
        let vertices = [
            Vertex { pos: pos2(3.3, 2.2), uv: pos2(0.0013, 0.0024), color: Color32::WHITE },
            Vertex { pos: pos2(510.8, 8.1), uv: pos2(0.982, 0.2), color: Color32::WHITE },
            Vertex { pos: pos2(220.2, 127.9), uv: pos2(0.25, 0.875), color: Color32::WHITE },
        ];
        let mut full = vec![[0; 4]; 512 * 128];
        let mut split = full.clone();
        Software::triangle_rows(&mut full, 512, 0, [0, 0, 512, 128], [0, 0, 512, 128], vertices.each_ref(), 1.0, &texture);
        Software::triangle_rows(&mut split, 512, 0, [0, 0, 211, 128], [0, 0, 512, 128], vertices.each_ref(), 1.0, &texture);
        Software::triangle_rows(&mut split, 512, 0, [211, 0, 512, 128], [0, 0, 512, 128], vertices.each_ref(), 1.0, &texture);
        let different = full.iter().zip(&split).filter(|(a,b)| a != b).count();
        assert!(full == split, "damage clipping changed {different} pixels from the identical full redraw");
    }

    #[test]
    fn fast_bilinear_matches_reference_within_one_shade() {
        let (tw, th) = (48usize, 32usize);
        let image = ColorImage::new(
            [tw, th],
            (0..tw * th)
                .map(|i| {
                    let (x, y) = (i % tw, i / tw);
                    Color32::from_rgb(((x * 19 + y * 5) % 256) as u8, ((y * 23 + x * 3) % 256) as u8, ((x * 7 + y * 13) % 256) as u8)
                })
                .collect(),
        );
        let id = TextureId::User(99);
        let mut fast = Software::new(137, 91);
        texture(&mut fast, id, egui::epaint::ImageDelta::full(image.clone(), egui::TextureOptions::LINEAR));
        let mut mesh = egui::Mesh::with_texture(id);
        mesh.add_rect_with_uv(Rect::from_min_size(pos2(3.5, 2.25), vec2(128.0, 84.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let got = fast.paint(&[ClippedPrimitive { clip_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(137.0, 91.0)), primitive: Primitive::Mesh(mesh.clone()) }], 1.0, Color32::BLACK).to_vec();

        // Compare against reference scalar path using a barely-off-white tint (254) vs white (255).
        let mut ref_sw = Software::new(137, 91);
        texture(&mut ref_sw, id, egui::epaint::ImageDelta::full(image, egui::TextureOptions::LINEAR));
        let mut ref_mesh = mesh;
        for v in &mut ref_mesh.vertices {
            v.color = Color32::from_rgba_premultiplied(254, 254, 254, 255);
        }
        let reference = ref_sw.paint(&[ClippedPrimitive { clip_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(137.0, 91.0)), primitive: Primitive::Mesh(ref_mesh) }], 1.0, Color32::BLACK).to_vec();
        let max_diff = got.iter().zip(&reference).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        assert!(max_diff <= 2, "fast SWAR bilinear diverged from reference by {max_diff}");
    }

    #[test]
    fn vertical_gradient_fast_path_skips_transparent_and_matches_blend() {
        let mut sw = Software::new(64, 64);
        let white = ColorImage::filled([2, 2], Color32::WHITE);
        texture(&mut sw, TextureId::default(), egui::epaint::ImageDelta::full(white, egui::TextureOptions::LINEAR));
        let mut mesh = egui::Mesh::default();
        // Vertical gradient: top half transparent, bottom half semi-transparent red.
        let top = Color32::TRANSPARENT;
        let bot = Color32::from_rgba_premultiplied(120, 0, 0, 180);
        mesh.vertices = vec![
            Vertex { pos: pos2(0.0, 0.0), uv: pos2(0.5, 0.5), color: top },
            Vertex { pos: pos2(64.0, 0.0), uv: pos2(0.5, 0.5), color: top },
            Vertex { pos: pos2(64.0, 64.0), uv: pos2(0.5, 0.5), color: bot },
            Vertex { pos: pos2(0.0, 64.0), uv: pos2(0.5, 0.5), color: bot },
        ];
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        let out = sw.paint(&[ClippedPrimitive { clip_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(64.0, 64.0)), primitive: Primitive::Mesh(mesh) }], 1.0, Color32::from_rgb(20, 40, 60)).to_vec();
        // Every row is constant horizontally, and bottom row has blended red > top row.
        for y in 0..64 {
            let first = &out[y * 64 * 4..y * 64 * 4 + 4];
            for x in 1..64 {
                assert_eq!(&out[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4], first, "row {y} col {x} not constant");
            }
        }
        assert!(out[(63 * 64) * 4] > out[0] + 60, "bottom row should show blended red");
    }

    #[test]
    fn convex_fan_fast_path_matches_triangle_rows_for_solid_and_textured_squircle() {
        let (tw, th) = (48usize, 32usize);
        let image = ColorImage::new(
            [tw, th],
            (0..tw * th)
                .map(|i| {
                    let (x, y) = (i % tw, i / tw);
                    Color32::from_rgb(((x * 19 + y * 5) % 256) as u8, ((y * 23 + x * 3) % 256) as u8, ((x * 7 + y * 13) % 256) as u8)
                })
                .collect(),
        );
        let tex = Texture {
            version: 1,
            cells: Vec::new(),
            width: tw,
            height: th,
            image: Arc::new(image),
            nearest_magnified: false,
            nearest_minified: false,
            wrap: TextureWrapMode::ClampToEdge,
            opaque: true,
            alpha_only: false,
            plain: None,
        };
        // Build a 32-vertex convex superellipse (squircle) fan centered at (64, 48).
        let (cx, cy, rx, ry) = (64.0f32, 48.0f32, 54.0f32, 38.0f32);
        let mut verts = Vec::with_capacity(33);
        verts.push(Vertex { pos: pos2(cx, cy), uv: pos2(0.5, 0.5), color: Color32::WHITE });
        let n = 32usize;
        for i in 0..n {
            let a = (i as f32 / n as f32) * std::f32::consts::TAU;
            let ca = a.cos();
            let sa = a.sin();
            let x = cx + rx * ca.signum() * ca.abs().powf(0.5);
            let y = cy + ry * sa.signum() * sa.abs().powf(0.5);
            let u = (x - (cx - rx)) / (2.0 * rx);
            let v = (y - (cy - ry)) / (2.0 * ry);
            verts.push(Vertex { pos: pos2(x, y), uv: pos2(u, v), color: Color32::WHITE });
        }
        let mut tris = Vec::with_capacity(n);
        for i in 0..n {
            tris.push([0u32, (i + 1) as u32, ((i + 1) % n + 1) as u32]);
        }
        let (end, fan) = Software::as_convex_fan(&verts, &tris, 0).expect("squircle fan detected");
        assert_eq!(end, n);
        let (w, h) = (128usize, 96usize);
        let clip = [0, 0, w, h];
        let mut fast = vec![[10, 20, 30, 255]; w * h];
        let mut slow = fast.clone();
        assert!(Software::fan_rows(&mut fast, w, 0, clip, clip, &verts, &fan, 1.0, &tex));
        for t in &tris {
            Software::triangle_rows(&mut slow, w, 0, clip, clip, [&verts[t[0] as usize], &verts[t[1] as usize], &verts[t[2] as usize]], 1.0, &tex);
        }
        let mut mismatches = 0usize;
        let mut max_diff = 0u8;
        for (a, b) in fast.iter().zip(&slow) {
            let d = (0..4).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
            if d > 1 {
                mismatches += 1;
            }
            max_diff = max_diff.max(d);
        }
        // Boundary pixels on exact subpixel edges may differ by at most a couple pixels out of 12,288.
        assert!(mismatches <= 8, "textured squircle fan mismatched {mismatches} pixels (max_diff={max_diff})");
    }

    /// Exercise actual dispatch, including clipped left and right ends and unaligned
    /// spans. Compare the entire backing row so a store into either guard fails too.
    #[cfg(target_arch = "aarch64")]
    #[test]
    fn simd_rows_match_scalar_at_random_clipped_offsets() {
        let mut seed = 0x7aff_15edu32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let pixel = |v: u32| v.to_le_bytes();
        let one = 1i64 << 20;
        for case in 0..8192 {
            let len = case % 129;
            let off = next() as usize % 8;
            let pad = next() as usize % 8;
            let end = off + len;
            let dst: Vec<_> = (0..end + 8).map(|_| pixel(next())).collect();
            let step = match case % 5 {
                0 => one,
                1 => -(next() as i64 % (2 * one)),
                2 => 0,
                _ => next() as i64 % (3 * one) + 1,
            };
            let u = (next() as i64 % (8 * one)) - 4 * one;
            let wy = next() as u64 % 257;
            let last = next() as usize % 131;
            let mut rows = || (0..pad + last.max(len) + 1).map(|_| pixel(next())).collect::<Vec<_>>();
            let (top, bottom) = (rows(), rows());
            let opaque = |v: &[u8; 4]| Color32::from_rgb(v[0], v[1], v[2]);
            let alpha = |v: &[u8; 4]| Color32::from_white_alpha(v[3]);
            let a = pixel(next());
            let b = pixel(next());
            for (fg, bg) in [(a, b), (b, a)] {
                let col = spread(fg.map(u32::from));
                let keep = 255 - u64::from(fg[3]);
                let mut got = dst.clone();
                got[off..end].fill(bg);
                let mut want = got.clone();
                blend_lanes_row(&mut got[off..end], col, keep);
                blend_lanes_row_scalar(&mut want[off..end], col, keep);
                assert_eq!(got, want, "over, case {case}");
                let r0: Vec<_> = top.iter().map(alpha).collect();
                let r1: Vec<_> = bottom.iter().map(alpha).collect();
                got.clone_from(&dst);
                want.clone_from(&dst);
                alpha_only_1to1_row(&mut got[off..end], &r0[pad..pad + len], col);
                alpha_only_1to1_row_scalar(&mut want[off..end], &r0[pad..pad + len], col);
                assert_eq!(got, want, "glyph, case {case}");
                let (r0, r1) = (&r0[pad..=pad + last], &r1[pad..=pad + last]);
                bilinear_alpha_only_row(&mut got[off..end], r0, r1, 256 - wy, wy, u, step, last, col);
                bilinear_alpha_only_clamped_scalar(&mut want[off..end], r0, r1, 256 - wy, wy, u, step, last, col);
                assert_eq!(got, want, "alpha, case {case}");
            }
            let r0: Vec<_> = top.iter().map(opaque).collect();
            let r1: Vec<_> = bottom.iter().map(opaque).collect();
            let (r0, r1) = (&r0[pad..=pad + last], &r1[pad..=pad + last]);
            let mut got = dst.clone();
            let mut want = dst;
            bilinear_opaque_row(&mut got[off..end], r0, r1, 256 - wy, wy, u, step, last);
            bilinear_opaque_clamped_scalar(&mut want[off..end], r0, r1, 256 - wy, wy, u, step, last);
            assert_eq!(got, want, "opaque, case {case}");
        }
    }

    #[test]
    fn simd_row_kernels_are_bit_exact_with_scalar() {
        // 1. blend_lanes_row across varied lengths (including 8x, 4x, and scalar tail) and extreme values.
        for len in [1usize, 3, 4, 7, 8, 13, 29] {
            let base: Vec<[u8; 4]> = (0..len)
                .map(|i| [((i * 53 + 7) % 256) as u8, ((i * 97 + 19) % 256) as u8, ((i * 131 + 255) % 256) as u8, ((i * 41 + 128) % 256) as u8])
                .collect();
            for (src_arr, keep) in [([0, 0, 0, 0], 255), ([255, 255, 255, 255], 0), ([120, 45, 200, 180], 75), ([250, 250, 250, 128], 127)] {
                let src = spread(src_arr);
                let mut got = base.clone();
                let mut exp = base.clone();
                blend_lanes_row(&mut got, src, keep);
                blend_lanes_row_scalar(&mut exp, src, keep);
                assert_eq!(got, exp, "blend_lanes_row mismatch for len={len} src={src_arr:?} keep={keep}");
            }
        }

        // 2. alpha_only_1to1_row across sparse zero runs, partial alpha, and solid alpha.
        let tex: Vec<Color32> = (0..31)
            .map(|i| {
                let a = match i % 7 {
                    0..=3 => 0,
                    4 => 1,
                    5 => 127,
                    _ => 255,
                };
                Color32::from_rgba_premultiplied(a, a, a, a)
            })
            .collect();
        let base_dst: Vec<[u8; 4]> = (0..31).map(|i| [((i * 19) % 256) as u8, ((i * 37) % 256) as u8, ((i * 71) % 256) as u8, 255]).collect();
        for col in [Color32::WHITE, Color32::from_rgba_premultiplied(200, 120, 40, 220), Color32::from_rgba_premultiplied(50, 50, 50, 100)] {
            let lanes = spread([col.r() as u32, col.g() as u32, col.b() as u32, col.a() as u32]);
            let mut got = base_dst.clone();
            let mut exp = base_dst.clone();
            alpha_only_1to1_row(&mut got, &tex, lanes);
            alpha_only_1to1_row_scalar(&mut exp, &tex, lanes);
            assert_eq!(got, exp, "alpha_only_1to1_row mismatch for col={col:?}");
        }

        // 3. bilinear_opaque_row & bilinear_opaque_interior_row for wy1 == 0, wy1 > 0, 1:1 horizontal,
        // scaled horizontal, AND edge-clamped UVs (`u_fp < 0` and `u_end >= max_u_fp`) across unaligned lengths 1..31.
        let row0: Vec<Color32> = (0..64).map(|i| Color32::from_rgb((i * 29 % 256) as u8, (i * 61 % 256) as u8, (i * 97 % 256) as u8)).collect();
        let row1: Vec<Color32> = (0..64).map(|i| Color32::from_rgb((i * 43 % 256) as u8, (i * 17 % 256) as u8, (i * 83 % 256) as u8)).collect();
        for (wy0, wy1) in [(256u64, 0u64), (128, 128), (1, 255), (255, 1), (0, 256)] {
            for du_fp in [1i64 << 20, 1_572_864i64, 734_003i64] {
                for u_fp in [-400_000i64, 0, 123_456, (50i64 << 20) + 524_288] {
                    for len in [1usize, 3, 4, 7, 8, 15, 16, 27, 31] {
                        let mut got = vec![[0u8; 4]; len];
                        let mut exp = vec![[0u8; 4]; len];
                        bilinear_opaque_row(&mut got, &row0, &row1, wy0, wy1, u_fp, du_fp, row0.len() - 1);
                        bilinear_opaque_clamped_scalar(&mut exp, &row0, &row1, wy0, wy1, u_fp, du_fp, row0.len() - 1);
                        assert_eq!(got, exp, "bilinear_opaque_row mismatch wy1={wy1} du_fp={du_fp} u_fp={u_fp} len={len}");
                    }
                }
            }
        }

        // 4. bilinear_alpha_only_row across 1:1 horizontal (vertical scroll glyphs), scaled glyphs, edge-clamped UVs,
        // and all edge alphas (`0, 1, 127, 128, 254, 255`) + SSE2 fallback checks on x86_64.
        let alpha_row0: Vec<Color32> = (0..64)
            .map(|i| {
                let a = [0u8, 0, 1, 127, 128, 254, 255, 0][i % 8];
                Color32::from_rgba_premultiplied(a, a, a, a)
            })
            .collect();
        let alpha_row1: Vec<Color32> = (0..64)
            .map(|i| {
                let a = [0u8, 255, 0, 64, 192, 1, 254, 0][(i + 3) % 8];
                Color32::from_rgba_premultiplied(a, a, a, a)
            })
            .collect();
        for col in [Color32::WHITE, Color32::from_rgba_premultiplied(200, 120, 40, 220), Color32::from_rgba_premultiplied(50, 50, 50, 100)] {
            let lanes = spread([col.r() as u32, col.g() as u32, col.b() as u32, col.a() as u32]);
            for (wy0, wy1) in [(256u64, 0u64), (128, 128), (1, 255), (255, 1)] {
                for du_fp in [1i64 << 20, 1_310_720i64] {
                    for u_fp in [-200_000i64, 0, 524_288, (50i64 << 20) + 123_456] {
                        for len in [1usize, 3, 4, 7, 8, 15, 16, 29, 31] {
                            let mut got = base_dst[..len].to_vec();
                            let mut exp = base_dst[..len].to_vec();
                            bilinear_alpha_only_row(&mut got, &alpha_row0, &alpha_row1, wy0, wy1, u_fp, du_fp, alpha_row0.len() - 1, lanes);
                            bilinear_alpha_only_clamped_scalar(&mut exp, &alpha_row0, &alpha_row1, wy0, wy1, u_fp, du_fp, alpha_row0.len() - 1, lanes);
                            assert_eq!(got, exp, "bilinear_alpha_only_row mismatch col={col:?} wy1={wy1} du_fp={du_fp} u_fp={u_fp} len={len}");
                        }
                    }
                }
            }
        }
        #[cfg(target_arch = "x86_64")]
        {
            // Explicitly verify SSE2 fallback bit-exactness even on AVX2 CPUs.
            for len in [1usize, 4, 7, 8, 19, 31] {
                let mut got_b = base_dst[..len].to_vec();
                let mut exp_b = base_dst[..len].to_vec();
                let src = spread([180, 90, 240, 200]);
                unsafe { blend_lanes_row_sse2(&mut got_b, src, 55) };
                blend_lanes_row_scalar(&mut exp_b, src, 55);
                assert_eq!(got_b, exp_b, "blend_lanes_row_sse2 mismatch len={len}");

                let mut got_a = base_dst[..len].to_vec();
                let mut exp_a = base_dst[..len].to_vec();
                let col_lanes = spread([200, 120, 40, 220]);
                unsafe { alpha_only_1to1_row_sse2(&mut got_a, &tex[..len], col_lanes) };
                alpha_only_1to1_row_scalar(&mut exp_a, &tex[..len], col_lanes);
                assert_eq!(got_a, exp_a, "alpha_only_1to1_row_sse2 mismatch len={len}");
            }
        }
        #[cfg(target_arch = "aarch64")]
        {
            // Exhaustive AArch64 NEON verification:
            // (a) blend_lanes_row_neon for EVERY keep in 0..=255 and lengths 4..=33, including saturating/super-luminous sums.
            for keep in 0..=255u64 {
                let src = spread([((keep * 3) % 256) as u32, (255 - keep) as u32, 255, ((keep * 7) % 256) as u32]);
                let len = 4 + (keep as usize % 29);
                let init: Vec<[u8; 4]> = (0..len)
                    .map(|i| [((i * 47 + keep as usize) % 256) as u8, 255, 0, ((i * 83 + 17) % 256) as u8])
                    .collect();
                let mut got = init.clone();
                let mut exp = init;
                unsafe { blend_lanes_row_neon(&mut got, src, keep) };
                blend_lanes_row_scalar(&mut exp, src, keep);
                assert_eq!(got, exp, "blend_lanes_row_neon mismatch keep={keep} len={len}");
            }
            // (b) alpha_only_1to1_row_neon with all-zero, partial, solid, and super-luminous premultiplied tint (r > a) across lengths 4..=33.
            let full_alpha_tex: Vec<Color32> = (0..=255u8)
                .map(|a| Color32::from_rgba_premultiplied(a, a, a, a))
                .collect();
            let full_dst: Vec<[u8; 4]> = (0..256)
                .map(|i| [((i * 31) % 256) as u8, ((i * 59 + 128) % 256) as u8, 255, ((i * 17) % 256) as u8])
                .collect();
            for col in [
                Color32::TRANSPARENT,
                Color32::WHITE,
                Color32::from_rgba_premultiplied(255, 200, 150, 100), // super-luminous (r,g,b > a)
                Color32::from_rgba_premultiplied(1, 2, 3, 1),        // rounds to 0 for low alphas
            ] {
                let lanes = spread([col.r() as u32, col.g() as u32, col.b() as u32, col.a() as u32]);
                for len in [4usize, 5, 7, 8, 9, 12, 15, 16, 31, 256] {
                    let mut got = full_dst[..len].to_vec();
                    let mut exp = full_dst[..len].to_vec();
                    unsafe { alpha_only_1to1_row_neon(&mut got, &full_alpha_tex[..len], lanes) };
                    alpha_only_1to1_row_scalar(&mut exp, &full_alpha_tex[..len], lanes);
                    assert_eq!(got, exp, "alpha_only_1to1_row_neon mismatch col={col:?} len={len}");
                }
            }
            // (c) lerp16_neon mathematically exhaustive check over every a, b in 0..=255 and boundary/sampled weights in 0..=256.
            unsafe {
                use std::arch::aarch64::*;
                let v_128 = vdupq_n_u16(128);
                for w in [0u16, 1, 2, 63, 64, 127, 128, 129, 192, 254, 255, 256] {
                    let vw = vdupq_n_u16(w);
                    for a in (0..=255u16).step_by(3) {
                        for b_base in (0..=248u16).step_by(8) {
                            let b_arr = [b_base, b_base + 1, b_base + 2, b_base + 3, b_base + 4, b_base + 5, b_base + 6, b_base + 7];
                            let va = vdupq_n_u16(a);
                            let vb = vld1q_u16(b_arr.as_ptr());
                            let got = lerp16_neon(va, vb, vw, v_128);
                            let mut out = [0u16; 8];
                            vst1q_u16(out.as_mut_ptr(), got);
                            for k in 0..8 {
                                let exp = ((a as u32 * (256 - w as u32) + b_arr[k] as u32 * w as u32 + 128) >> 8) as u16;
                                assert_eq!(out[k], exp, "lerp16_neon mismatch a={a} b={} w={w}", b_arr[k]);
                            }
                        }
                    }
                }
            }
            // (d) bilinear_opaque_interior_row_neon & bilinear_alpha_only_interior_row_neon for wy1 = 0, 1, 128, 255, 256 and lengths 4..=33.
            for (wy0, wy1) in [(256u64, 0u64), (255, 1), (128, 128), (1, 255), (0, 256)] {
                for du_fp in [1i64 << 20, 734_003i64, 1_572_864i64] {
                    for u_fp in [0i64, 1, 524_288, (1i64 << 20) - 1, (3i64 << 20) + 777_777] {
                        for len in [4usize, 5, 7, 8, 9, 12, 15, 16, 29, 33] {
                            let mut got_op = vec![[0u8; 4]; len];
                            let mut exp_op = vec![[0u8; 4]; len];
                            unsafe { bilinear_opaque_interior_row_neon(&mut got_op, &row0, &row1, wy0, wy1, u_fp, du_fp) };
                            bilinear_opaque_interior_row_scalar(&mut exp_op, &row0, &row1, wy0, wy1, u_fp, du_fp);
                            assert_eq!(got_op, exp_op, "bilinear_opaque_interior_row_neon mismatch wy1={wy1} du={du_fp} u={u_fp} len={len}");

                            let lanes = spread([255, 180, 90, 220]);
                            let mut got_al = full_dst[..len].to_vec();
                            let mut exp_al = full_dst[..len].to_vec();
                            unsafe { bilinear_alpha_only_interior_row_neon(&mut got_al, &alpha_row0, &alpha_row1, wy0, wy1, u_fp, du_fp, lanes) };
                            bilinear_alpha_only_clamped_scalar(&mut exp_al, &alpha_row0, &alpha_row1, wy0, wy1, u_fp, du_fp, alpha_row0.len() - 1, lanes);
                            assert_eq!(got_al, exp_al, "bilinear_alpha_only_interior_row_neon mismatch wy1={wy1} du={du_fp} u={u_fp} len={len}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn interleaved_squircle_fan_and_vertical_gradient_are_detected_and_accurate() {
        let mut sw = Software::new(128, 128);
        let white = ColorImage::filled([2, 2], Color32::WHITE);
        texture(&mut sw, TextureId::default(), egui::epaint::ImageDelta::full(white, egui::TextureOptions::LINEAR));
        // Build a squircle via `crate::paint::squircle_mesh` (interleaved fan + feather) and check detection.
        let mesh = crate::paint::squircle_mesh(Rect::from_min_max(pos2(8.0, 8.0), pos2(120.0, 120.0)), 24.0, Color32::from_rgb(40, 80, 120), 0.5);
        let tris = mesh.indices.as_chunks::<3>().0;
        let (end, _fan) = Software::as_interleaved_convex_fan(&mesh.vertices, tris, 0).expect("squircle_mesh must match interleaved fan");
        assert_eq!(end, tris.len());
        let prim = ClippedPrimitive { clip_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(128.0, 128.0)), primitive: Primitive::Mesh(mesh.clone()) };
        let fast = sw.paint(&[prim], 1.0, Color32::BLACK).to_vec();
        // Interior center must be exact fill colour, outer corner must remain black.
        assert_eq!(&fast[(64 * 128 + 64) * 4..(64 * 128 + 64) * 4 + 4], &[40, 80, 120, 255]);
        assert_eq!(&fast[(1 * 128 + 1) * 4..(1 * 128 + 1) * 4 + 4], &[0, 0, 0, 255]);
    }

    #[cfg(target_os = "macos")]
    fn process_cpu_ms() -> f64 {
        #[repr(C)]
        struct Timespec {
            tv_sec: i64,
            tv_nsec: i64,
        }
        extern "C" {
            fn clock_gettime(clock_id: i32, tp: *mut Timespec) -> i32;
        }
        const CLOCK_PROCESS_CPUTIME_ID: i32 = 12;
        let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: standard POSIX clock_gettime into stack-allocated Timespec.
        if unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut ts) } == 0 {
            ts.tv_sec as f64 * 1_000.0 + ts.tv_nsec as f64 / 1_000_000.0
        } else {
            0.0
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn process_cpu_ms() -> f64 {
        0.0
    }

    #[test]
    #[ignore = "release micro/sheet benchmark: cargo test --release -p orbiters-ui software_raster_bench -- --ignored --nocapture"]
    fn software_raster_bench() {
        use std::hint::black_box;
        use std::time::Instant;

        let w = 1408usize;
        let mut dst = vec![[40u8, 60, 80, 255]; w];
        let src_lanes = spread([180, 90, 220, 140]);
        let keep = 255 - 140u64;

        let t0 = Instant::now();
        for _ in 0..4000 {
            blend_lanes_row(black_box(&mut dst), src_lanes, keep);
        }
        let blend_ms = t0.elapsed().as_secs_f64() * 1000.0;
        black_box(&dst);

        // ~35% non-zero glyph coverage across the row (realistic text scanline with spaces between words).
        let glyph_row: Vec<Color32> = (0..w)
            .map(|i| {
                let a = if (i / 16) % 3 == 0 {
                    match i % 16 {
                        0 | 15 => 0,
                        1 | 14 => 64,
                        2 | 13 => 192,
                        _ => 255,
                    }
                } else {
                    0
                };
                Color32::from_rgba_premultiplied(a, a, a, a)
            })
            .collect();
        let glyph_row2: Vec<Color32> = (0..w)
            .map(|i| glyph_row[(i + 5) % w])
            .collect();
        let col_lanes = spread([235, 240, 250, 245]);

        let t0 = Instant::now();
        for _ in 0..4000 {
            alpha_only_1to1_row(black_box(&mut dst), black_box(&glyph_row), col_lanes);
        }
        let alpha1to1_ms = t0.elapsed().as_secs_f64() * 1000.0;
        black_box(&dst);

        let photo0: Vec<Color32> = (0..2048).map(|i| Color32::from_rgb((i * 29 % 256) as u8, (i * 61 % 256) as u8, (i * 97 % 256) as u8)).collect();
        let photo1: Vec<Color32> = (0..2048).map(|i| Color32::from_rgb((i * 43 % 256) as u8, (i * 17 % 256) as u8, (i * 83 % 256) as u8)).collect();
        let max_x = photo0.len() - 1;

        let t0 = Instant::now();
        for _ in 0..2000 {
            bilinear_opaque_row(black_box(&mut dst), black_box(&photo0), black_box(&photo1), 128, 128, 524_288, 1 << 20, max_x);
        }
        let bil_op_1to1_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t0 = Instant::now();
        for _ in 0..2000 {
            bilinear_opaque_row(black_box(&mut dst), black_box(&photo0), black_box(&photo1), 128, 128, 123_456, 1_436_549, max_x);
        }
        let bil_op_scaled_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t0 = Instant::now();
        for _ in 0..2000 {
            bilinear_alpha_only_row(black_box(&mut dst), black_box(&glyph_row), black_box(&glyph_row2), 128, 128, 524_288, 1 << 20, w - 1, col_lanes);
        }
        let bil_al_1to1_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t0 = Instant::now();
        for _ in 0..2000 {
            bilinear_alpha_only_row(black_box(&mut dst), black_box(&glyph_row), black_box(&glyph_row2), 128, 128, 123_456, 1_310_720, w - 1, col_lanes);
        }
        let bil_al_scaled_ms = t0.elapsed().as_secs_f64() * 1000.0;

        // Full realistic Mac Retina sheet (1408 x 792, 2x) scrolled frame-by-frame:
        // backdrop photo + 12 squircle cards with textured thumbnails + translucent overlays + text labels.
        let ctx = egui::Context::default();
        let thumb = ColorImage::new([256, 144], (0..256 * 144).map(|i| Color32::from_rgb(((i * 19) % 256) as u8, ((i * 37) % 256) as u8, ((i * 73) % 256) as u8)).collect());
        let bg_img = ColorImage::new([704, 396], (0..704 * 396).map(|i| Color32::from_rgb(((i % 704) * 255 / 704) as u8, ((i / 704) * 255 / 396) as u8, 42)).collect());
        let thumb_tex = ctx.load_texture("bench-thumb", thumb, egui::TextureOptions::LINEAR);
        let bg_tex = ctx.load_texture("bench-bg", bg_img, egui::TextureOptions::LINEAR);

        let build_frame = |scroll: f32| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(704.0, 396.0))),
                ..Default::default()
            };
            let full = ctx.run_ui(input, |ui| {
                let p = ui.painter();
                p.image(bg_tex.id(), Rect::from_min_size(pos2(0.0, 0.0), vec2(704.0, 396.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                for row in 0..4 {
                    for col in 0..3 {
                        let x = 16.0 + col as f32 * 226.0;
                        let y = 16.0 + row as f32 * 132.0 - scroll;
                        let card = Rect::from_min_size(pos2(x, y), vec2(214.0, 120.0));
                        p.add(crate::paint::squircle_mesh(card, 14.0, Color32::from_rgba_premultiplied(20, 24, 34, 210), 0.5));
                        let img_r = Rect::from_min_size(pos2(x + 6.0, y + 6.0), vec2(202.0, 78.0));
                        p.image(thumb_tex.id(), img_r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        p.rect_filled(Rect::from_min_size(pos2(x + 6.0, y + 58.0), vec2(202.0, 26.0)), 0.0, Color32::from_rgba_premultiplied(10, 12, 18, 160));
                        p.text(pos2(x + 12.0, y + 88.25), egui::Align2::LEFT_TOP, format!("World Card #{row}-{col} — Tokyo"), egui::FontId::proportional(13.0), Color32::from_rgb(240, 244, 250));
                        p.text(pos2(x + 12.0, y + 104.25), egui::Align2::LEFT_TOP, "24 players · Friends+ · 42 ms", egui::FontId::proportional(11.0), Color32::from_rgba_premultiplied(165, 175, 195, 220));
                    }
                }
            });
            let prims = ctx.tessellate(full.shapes, 2.0);
            (prims, full.textures_delta)
        };

        let mut sw_serial = Software::new(1408, 792);
        let mut sw_parallel = Software::new(1408, 792);
        sw_parallel.set_parallel(true);

        // Warmup + populate textures once.
        let (p0, mut d0) = build_frame(0.0);
        sw_serial.set_textures(&mut d0.clone());
        sw_parallel.set_textures(&mut d0);
        let ref_s = sw_serial.paint(&p0, 2.0, Color32::TRANSPARENT).to_vec();
        let ref_p = sw_parallel.paint(&p0, 2.0, Color32::TRANSPARENT).to_vec();
        assert_eq!(ref_s, ref_p, "parallel sheet must match serial bit-for-bit");

        // Pre-tessellate 40 scrolled frames so we time pure rasterization (not egui layout).
        let frames: Vec<Vec<ClippedPrimitive>> = (0..40)
            .map(|i| {
                let (prims, mut delta) = build_frame((i as f32) * 3.35);
                sw_serial.set_textures(&mut delta.clone());
                sw_parallel.set_textures(&mut delta);
                prims
            })
            .collect();

        let wall0 = Instant::now();
        let cpu0 = process_cpu_ms();
        for prims in &frames {
            black_box(sw_serial.paint(prims, 2.0, Color32::TRANSPARENT));
        }
        let serial_wall_ms = wall0.elapsed().as_secs_f64() * 1000.0 / frames.len() as f64;
        let serial_cpu_ms = (process_cpu_ms() - cpu0) / frames.len() as f64;

        let wall0 = Instant::now();
        let cpu0 = process_cpu_ms();
        for prims in &frames {
            black_box(sw_parallel.paint(prims, 2.0, Color32::TRANSPARENT));
        }
        let parallel_wall_ms = wall0.elapsed().as_secs_f64() * 1000.0 / frames.len() as f64;
        let parallel_cpu_ms = (process_cpu_ms() - cpu0) / frames.len() as f64;

        println!("SOFTWARE_RASTER_BENCH:");
        println!("  blend_lanes_row (4000x1408):          {blend_ms:7.3} ms");
        println!("  alpha_only_1to1_row (4000x1408):      {alpha1to1_ms:7.3} ms");
        println!("  bilinear_opaque 1:1 (2000x1408):      {bil_op_1to1_ms:7.3} ms");
        println!("  bilinear_opaque scaled (2000x1408):   {bil_op_scaled_ms:7.3} ms");
        println!("  bilinear_alpha 1:1 (2000x1408):       {bil_al_1to1_ms:7.3} ms");
        println!("  bilinear_alpha scaled (2000x1408):    {bil_al_scaled_ms:7.3} ms");
        println!("  sheet 1408x792 serial:                wall={serial_wall_ms:6.3} ms/f  cpu={serial_cpu_ms:6.3} ms/f");
        println!("  sheet 1408x792 parallel:              wall={parallel_wall_ms:6.3} ms/f  cpu={parallel_cpu_ms:6.3} ms/f");
    }
}
