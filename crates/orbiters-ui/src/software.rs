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
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Persistent band workers for parallel CPU rasterisation: avoids spawning and joining OS threads on every
/// scroll frame, and parks all workers on a condvar at rest (zero idle CPU).
struct BandPool {
    run: Mutex<()>,
    workers: usize,
    state: Arc<(Mutex<BandState>, Condvar)>,
}

struct BandState {
    gen: u64,
    job: Option<BandJob>,
    remaining: usize,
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
    rows_per_band: usize,
    bands: usize,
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
            let state = Arc::new((Mutex::new(BandState { gen: 0, job: None, remaining: 0 }), Condvar::new()));
            let mut workers = 0usize;
            for worker in 0..wanted {
                let shared = state.clone();
                if std::thread::Builder::new()
                    .name(format!("ui-raster-{worker}"))
                    .spawn(move || {
                        let band = worker + 1;
                        let mut seen = 0u64;
                        let mut guard = shared.0.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            while guard.gen == seen {
                                guard = shared.1.wait(guard).unwrap_or_else(|e| e.into_inner());
                            }
                            seen = guard.gen;
                            let job = guard.job;
                            drop(guard);
                            if let Some(job) = job {
                                if band < job.bands {
                                    // SAFETY: `band` operates on a disjoint slice of `pixels_ptr`, and the caller waits
                                    // until `remaining == 0` before returning or mutating `ctx`/`pixels`.
                                    unsafe { run_band(job, band) };
                                }
                                guard = shared.0.lock().unwrap_or_else(|e| e.into_inner());
                                guard.remaining = guard.remaining.saturating_sub(1);
                                if guard.remaining == 0 {
                                    shared.1.notify_all();
                                }
                                continue;
                            }
                            guard = shared.0.lock().unwrap_or_else(|e| e.into_inner());
                        }
                    })
                    .is_ok()
                {
                    workers += 1;
                }
            }
            Self { run: Mutex::new(()), workers, state }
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
        let max_bands = (self.workers + 1).min(span.div_ceil(24).max(1));
        if max_bands <= 1 || self.workers == 0 {
            let start = base_row * width;
            let end = end_row * width;
            f(&mut pixels[start..end], base_row);
            return;
        }
        let rows_per_band = span.div_ceil(max_bands);
        let bands = span.div_ceil(rows_per_band).min(self.workers + 1);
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
            rows_per_band,
            bands,
        };
        {
            let mut guard = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
            guard.job = Some(job);
            guard.remaining = self.workers;
            guard.gen = guard.gen.wrapping_add(1);
            self.state.1.notify_all();
        }
        // Calling thread executes band 0 while persistent workers run bands 1..bands.
        // SAFETY: band 0 is disjoint from bands 1..bands.
        unsafe { run_band(job, 0) };
        let mut guard = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        while guard.remaining > 0 {
            guard = self.state.1.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        guard.job = None;
    }
}

unsafe fn run_band(job: BandJob, band: usize) {
    let start_row = job.base_row + band * job.rows_per_band;
    if start_row >= job.end_row {
        return;
    }
    let end_row = (start_row + job.rows_per_band).min(job.end_row);
    let start = start_row * job.width;
    let end = (end_row * job.width).min(job.pixels_len);
    if start >= end {
        return;
    }
    let slice = unsafe { std::slice::from_raw_parts_mut((job.pixels_ptr as *mut [u8; 4]).add(start), end - start) };
    let func: unsafe fn(usize, &mut [[u8; 4]], usize) = unsafe { std::mem::transmute(job.func) };
    unsafe { func(job.ctx, slice, start_row) };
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
    /// Reused scratch storage for primitive clip rects and tile-change flags.
    clips: Vec<Option<[usize; 4]>>,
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
        let areas = self.changed_areas(primitives, &clips, pixels_per_point, clear);
        self.damage = areas.iter().copied().reduce(around).map(|a| a.map(|v| v as u32));
        let width = self.width;
        let backdrop = self.backdrop.as_deref();
        let textures = &self.textures;
        let inv_ppp = if pixels_per_point > 0.0 { 1.0 / pixels_per_point } else { 0.0 };
        let paint_rows = |pixels: &mut [[u8; 4]], from: usize| {
            let band = [0, from, width, from + pixels.len() / width];
            for area in &areas {
                let Some(area) = within(*area, band) else { continue };
                for y in area[1]..area[3] {
                    let row = &mut pixels[(y - from) * width + area[0]..(y - from) * width + area[2]];
                    match backdrop {
                        Some(b) => row.copy_from_slice(&b[y * width + area[0]..y * width + area[2]]),
                        None => row.fill([clear.r(), clear.g(), clear.b(), clear.a()]),
                    }
                }
                for (p, clip) in primitives.iter().zip(&clips) {
                    let Primitive::Mesh(mesh) = &p.primitive else { continue };
                    let Some(original_clip) = *clip else { continue };
                    let Some(clip) = within(original_clip, area) else { continue };
                    let Some(texture) = textures.get(&mesh.texture_id) else { continue };
                    // Conservative point-space bounds for cheap per-band triangle rejection before
                    // entering `triangle_rows` (with 12 bands, ~90% of triangles sit outside the band).
                    let clip_x0 = (clip[0] as f32) * inv_ppp - 1.0;
                    let clip_y0 = (clip[1] as f32) * inv_ppp - 1.0;
                    let clip_x1 = (clip[2] as f32) * inv_ppp + 1.0;
                    let clip_y1 = (clip[3] as f32) * inv_ppp + 1.0;
                    let verts = &mesh.vertices;
                    for t in mesh.indices.as_chunks::<3>().0 {
                        let v0 = &verts[t[0] as usize];
                        let v1 = &verts[t[1] as usize];
                        let v2 = &verts[t[2] as usize];
                        let min_y = v0.pos.y.min(v1.pos.y).min(v2.pos.y);
                        let max_y = v0.pos.y.max(v1.pos.y).max(v2.pos.y);
                        if max_y <= clip_y0 || min_y >= clip_y1 {
                            continue;
                        }
                        let min_x = v0.pos.x.min(v1.pos.x).min(v2.pos.x);
                        let max_x = v0.pos.x.max(v1.pos.x).max(v2.pos.x);
                        if max_x <= clip_x0 || min_x >= clip_x1 {
                            continue;
                        }
                        Self::triangle_rows(pixels, width, from, clip, original_clip, [v0, v1, v2], pixels_per_point, texture);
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
    fn changed_areas(&mut self, primitives: &[ClippedPrimitive], clips: &[Option<[usize; 4]>], ppp: f32, clear: Color32) -> Vec<[usize; 4]> {
        let (cols, rows) = (self.width.div_ceil(TILE), self.height.div_ceil(TILE));
        let mut next = std::mem::take(&mut self.next_tiles);
        next.clear();
        next.resize(cols * rows, 0);
        let scale = mix(0, ppp.to_bits() as u64);
        for (p, clip) in primitives.iter().zip(clips) {
            let Primitive::Mesh(mesh) = &p.primitive else { continue };
            let Some(clip) = *clip else { continue };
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
            for t in mesh.indices.as_chunks::<3>().0 {
                let v = [&verts[t[0] as usize], &verts[t[1] as usize], &verts[t[2] as usize]];
                let Some([x0, y0, x1, y1]) = bounds(v.map(|v| [v.pos.x * ppp, v.pos.y * ppp]), clip) else { continue };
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
        let coeffs = |a: [f32; 2], b: [f32; 2]| (a[1] - b[1], b[0] - a[0], a[0] * b[1] - a[1] * b[0]);
        let e = [coeffs(p[1], p[2]), coeffs(p[2], p[0]), coeffs(p[0], p[1])];
        // Pixels exactly on a shared edge belong to one triangle only (top-left rule), so nothing blends twice.
        let top_left = |a: [f32; 2], b: [f32; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            dy < 0.0 || (dy == 0.0 && dx > 0.0)
        };
        let tl = [top_left(p[1], p[2]), top_left(p[2], p[0]), top_left(p[0], p[1])];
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
                let k = e.map(|(_, b, c)| b * py + c);
                let w_at = |x: usize| {
                    let px = x as f32 + 0.5;
                    [e[0].0 * px + k[0], e[1].0 * px + k[1], e[2].0 * px + k[2]]
                };
                let (mut lo, mut hi) = (min_x as f32, max_x as f32);
                for i in 0..3 {
                    let a = e[i].0;
                    if a > 0.0 {
                        lo = lo.max(-k[i] / a - 1.5);
                    } else if a < 0.0 {
                        hi = hi.min(-k[i] / a + 1.5);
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
                    for px in row {
                        blend_lanes(px, lanes, keep);
                    }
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
            let k = e.map(|(_, b, c)| b * py + c);
            let w_at = |x: usize| {
                let px = x as f32 + 0.5;
                [e[0].0 * px + k[0], e[1].0 * px + k[1], e[2].0 * px + k[2]]
            };
            // Each edge bounds the row on one side; a pixel of slack absorbs rounding, the exact test decides.
            let (mut lo, mut hi) = (min_x as f32, max_x as f32);
            for i in 0..3 {
                let a = e[i].0;
                if a > 0.0 {
                    lo = lo.max(-k[i] / a - 1.5);
                } else if a < 0.0 {
                    hi = hi.min(-k[i] / a + 1.5);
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
                        for (px, texel) in row[..whole].iter_mut().zip(&from_row[tx.min(texture.width)..]) {
                            *px = texel.to_array();
                        }
                        row[whole..].fill(from_row[texture.width - 1].to_array());
                        continue;
                    }
                    // 1:1 pixel-aligned font glyph or icon: exact bit-for-bit SWAR modulate & blend.
                    let edge_texel = from_row[texture.width - 1];
                    if texture.alpha_only {
                        let paint_alpha_texel = |px: &mut [u8; 4], a: u8| {
                            if a == 0 {
                                return;
                            }
                            let prod = flat_col_lanes * (a as u64) + 0x0080_0080_0080_0080;
                            let src = ((prod + ((prod >> 8) & LANES)) >> 8) & LANES;
                            let src_a = src >> 48;
                            if src_a >= 255 {
                                *px = pack_lanes(src);
                            } else if src != 0 {
                                blend_lanes(px, src, 255 - src_a);
                            }
                        };
                        for (px, texel) in row[..whole].iter_mut().zip(&from_row[tx.min(texture.width)..]) {
                            paint_alpha_texel(px, texel.a());
                        }
                        if whole < row.len() {
                            let a = edge_texel.a();
                            if a != 0 {
                                for px in &mut row[whole..] {
                                    paint_alpha_texel(px, a);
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
                        let (lanes, keep) = (spread(src), 255 - src[3] as u64);
                        for px in row {
                            blend_lanes(px, lanes, keep);
                        }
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
                let interior_all = du_fp >= 0
                    && u_fp >= 0
                    && max_x_idx > 0
                    && u_fp.saturating_add(du_fp.saturating_mul(row.len().saturating_sub(1) as i64)) < max_u_fp;

                if is_white && texture.opaque {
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
                    } else if interior_all {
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
                } else if texture.alpha_only {
                    // Sub-pixel / scaled font glyphs: scalar bilinear on the single alpha channel + SWAR tint.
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

}
