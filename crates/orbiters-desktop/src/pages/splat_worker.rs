//! The 3D view drawn on the processor's integrated GPU while the window draws on the graphics card
//! ([`orbiters_core::settings::ViewGpu`]): a thread of its own renders the splats on a device there, reads each frame
//! back and hands it over, and the window uploads the newest to a texture on its own device and shows it. Only those
//! pictures reach the graphics card (1.6 MB a frame while the camera moves, at most [`super::splats`]'s moving pixels).
//! The window never waits for the integrated GPU: a view asked for while a frame is drawn replaces the one asked
//! before, and the window shows the last frame until the next is there.

use orbiters_core::locks::*;
use super::splats::lit::{Lamps, Lit};
use super::splats::{Blit, BACKGROUND, REDRAW_CHECKS};
use eframe::egui_wgpu::{self, wgpu};
use orbiters_reconstruct::camera::Camera;
use orbiters_reconstruct::gpu::{Confidence, DepthOfField, FarField, Gpu, Target};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Frames drawn on the integrated GPU since the app started (the GPU bench counts them).
pub static DRAWN: AtomicU64 = AtomicU64::new(0);

/// A view of the splats: the camera, how poorly seen and far splats show, the depth of field, the auto focus's pixel
/// and the versions of the marks ([`Worker::set_marks`]) and the lights it draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub camera: Camera,
    pub confidence: Confidence,
    pub far: FarField,
    pub dof: DepthOfField,
    pub probe: Option<[f32; 2]>,
    pub marks: u64,
    /// Which lights it draws ([`Worker::set_lit`]).
    pub lit: u64,
}

/// A drawn frame: RGBA8, encoded sRGB, rows packed.
pub(super) struct Frame {
    size: (u32, u32),
    pub(super) pixels: Vec<u8>,
}

#[derive(Default)]
struct State {
    /// The view asked for last and how many were before it, until the thread takes it.
    asked: Option<(Request, u64)>,
    /// The newest frame, and which view asked for it is of.
    frame: Option<(Frame, u64)>,
    error: Option<String>,
    /// The auto focus's distance under its probe, as last read back.
    focus: Option<f32>,
    /// Marks the next frame draws with (the selection's, `splats/select.rs`), until the thread takes them.
    marks: Option<(u64, Arc<Vec<u8>>)>,
    /// Lights the next frame draws with, until the thread takes them.
    lit: Option<Lit>,
    /// The number of the lights the newest frame shows ([`Request::lit`]), and of those it shows with every shadow.
    shows: (u64, u64),
    /// When the lights it shows last changed.
    lit_at: Option<Instant>,
    quit: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

/// The texture on the window's device that shows the last frame.
struct Shown {
    /// Told apart from every other one ([`super::splats::next_target`]).
    serial: u64,
    size: (u32, u32),
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    /// Frames shown in it.
    frames: u64,
    /// Which of the views asked for the last one is of ([`Worker::asked`]).
    of: u64,
}

/// The texture showing the last frame, for what draws over it (Edit in 3D's layers, `splats/edit3d.rs`).
#[derive(Clone)]
pub struct Latest(Arc<Mutex<Option<Shown>>>);

impl Latest {
    /// The texture, its size and how many frames it has shown.
    pub fn get(&self) -> Option<(wgpu::TextureView, (u32, u32), u64)> {
        let s = self.0.locked();
        s.as_ref().map(|s| (s.texture.create_view(&Default::default()), s.size, s.frames))
    }

    /// The texture once a frame is in it, and which one it is.
    pub fn target(&self) -> Option<(wgpu::TextureView, u64)> {
        let s = self.0.locked();
        s.as_ref().filter(|s| s.frames > 0).map(|s| (s.texture.create_view(&Default::default()), s.serial))
    }

    /// Which of the views asked for it shows ([`Worker::asked`]).
    pub fn of(&self) -> u64 {
        self.0.locked().as_ref().map_or(0, |s| s.of)
    }
}

pub struct Worker {
    shared: Arc<Shared>,
    shown: Arc<Mutex<Option<Shown>>>,
    last: Option<Request>,
    /// Views asked for so far.
    count: u64,
    /// The version of the marks handed over last (those `gpu` was started with: `marks`).
    marks: u64,
    /// Whether any were handed over: what the renderer was started with, its lights have not seen.
    marked: bool,
    /// The lights handed over last, and how many were.
    lit: (u64, Option<Lit>),
    /// Since when lights were handed over that no frame shows yet.
    unlit: Option<Instant>,
}

impl Worker {
    /// Starts drawing with `gpu`, a renderer on the integrated GPU's `device` and `queue` with the splats uploaded and
    /// marks of version `marks` set; `ctx` repaints for each frame.
    pub fn start(ctx: &egui::Context, gpu: Gpu, device: wgpu::Device, queue: wgpu::Queue, marks: u64) -> Self {
        let shared = Arc::new(Shared::default());
        let (s, ctx) = (shared.clone(), ctx.clone());
        std::thread::Builder::new().name("splats on the integrated GPU".into()).spawn(move || run(&s, &ctx, gpu, &device, &queue)).expect("thread"); // i18n: not shown
        Self { shared, shown: Arc::default(), last: None, count: 0, marks, marked: false, lit: (0, None), unlit: None }
    }

    /// Asks for this view, unless it is the one asked last.
    pub fn ask(&mut self, request: Request) {
        if self.last != Some(request) {
            self.last = Some(request);
            self.count += 1;
            self.shared.state.locked().asked = Some((request, self.count));
            self.shared.wake.notify_one();
        }
    }

    /// Which view was asked for last: the frames of it and of later ones come with this number or a higher one ([`Latest::of`]).
    pub fn asked(&self) -> u64 {
        self.count
    }

    /// Draws the splats with `marks` (one byte each: orbiters_reconstruct::gpu::Gpu::set_marks) from the next frame on;
    /// the request naming their `version` draws again.
    pub fn set_marks(&mut self, version: u64, marks: Arc<Vec<u8>>) {
        if self.marks != version || !self.marked {
            (self.marks, self.marked) = (version, true);
            self.shared.state.locked().marks = Some((version, marks));
        }
    }

    /// Lights the splats as `lit` says from the next frame on; the request naming their number ([`Worker::lit`]) draws again.
    pub(super) fn set_lit(&mut self, lit: Option<Lit>) {
        if lit.is_some() && self.lit.1 != lit {
            let mut s = self.shared.state.locked();
            if s.shows.0 >= self.lit.0 {
                self.unlit = Some(Instant::now());
            }
            self.lit = (self.lit.0 + 1, lit.clone());
            s.lit = lit;
        }
    }

    /// How long lights handed over have been missing in the view, counted from the last frame that showed newer ones (a lamp dragged along is
    /// always a little behind, and not missing).
    pub fn unlit_for(&self) -> Duration {
        let s = self.shared.state.locked();
        if s.shows.0 >= self.lit.0 {
            return Duration::ZERO;
        }
        self.unlit.into_iter().chain(s.lit_at).max().map_or(Duration::ZERO, |t| t.elapsed())
    }

    /// The number of the lights last handed over.
    pub fn lit(&self) -> u64 {
        self.lit.0
    }

    /// Whether the newest frame shows the lights handed over last, and whether with every shadow (the screenshot walk times both).
    pub fn lights_shown(&self) -> (bool, bool) {
        let (lit, whole) = self.shared.state.locked().shows;
        (lit >= self.lit.0, whole >= self.lit.0)
    }

    /// The version of the marks last handed over.
    pub fn marks(&self) -> u64 {
        self.marks
    }

    /// Why the last view could not be drawn.
    pub fn error(&self) -> Option<String> {
        self.shared.state.locked().error.clone()
    }

    /// The auto focus's distance under the probe of the last frame that had one.
    pub fn focus(&self) -> Option<f32> {
        self.shared.state.locked().focus
    }

    /// The paint callback that shows the last frame.
    pub fn callback(&self) -> impl egui_wgpu::CallbackTrait {
        FrameCallback { shared: self.shared.clone(), shown: self.shown.clone() }
    }

    /// Where the callback shows the last frame.
    pub fn shown(&self) -> Latest {
        Latest(self.shown.clone())
    }
}

impl Drop for Worker {
    /// The thread ends after the frame it may be drawing (not waited for: the window carries on).
    fn drop(&mut self) {
        self.shared.state.locked().quit = true;
        self.shared.wake.notify_one();
    }
}

/// The worker's thread: draws what is asked, then for a few frames asks the GPU whether a frame left splats out (its
/// tile count comes back later, [`Gpu::needs_redraw`]) and draws it again if so.
fn run(shared: &Shared, ctx: &egui::Context, mut gpu: Gpu, device: &wgpu::Device, queue: &wgpu::Queue) {
    let mut readback: Option<Readback> = None;
    let mut last: Option<(Request, u64)> = None;
    let mut checks = 0u8;
    let mut lamps = Lamps::apart();
    let mut lit: Option<Lit> = None;
    let mut marked: Option<(u64, Arc<Vec<u8>>)> = None;
    loop {
        let (asked, marks, new_lit) = {
            let mut s = shared.state.locked();
            let asked = loop {
                if s.quit {
                    return;
                }
                if let Some(r) = s.asked.take() {
                    break Some(r);
                }
                // A lamp still has to look around itself: the next frame at once.
                if lamps.due() {
                    break None;
                }
                if checks == 0 && !lamps.behind() {
                    s = shared.wake.wait_locked(s);
                    continue;
                }
                s = shared.wake.wait_timeout_locked(s, Duration::from_millis(16)).0;
                if s.asked.is_none() && !s.quit {
                    break None;
                }
            };
            (asked, s.marks.take(), s.lit.take())
        };
        if let Some(m) = marks {
            gpu.set_marks(&m.1);
            marked = Some(m);
        }
        lit = new_lit.or(lit);
        let (request, of) = match (asked, last) {
            (Some(r), _) => r,
            (None, Some(r)) if lamps.due() => r,
            (None, Some(r)) => {
                if checks == 0 {
                    continue;
                }
                checks -= 1;
                if !gpu.needs_redraw() {
                    continue;
                }
                r
            }
            (None, None) => {
                checks = 0;
                continue;
            }
        };
        gpu.confidence = request.confidence;
        gpu.far = request.far;
        gpu.dof = request.dof;
        gpu.probe = request.probe;
        let (w, h) = (request.camera.width, request.camera.height);
        let lighted = lamps.follow(&mut gpu, lit.as_ref(), marked.as_ref().map(|(v, m)| (*v, m.as_slice())));
        let drawn = lighted.and_then(|_| gpu.step(&request.camera, BACKGROUND, Target::None, None)).and_then(|_| {
            let r = match readback.take() {
                Some(r) if r.size == (w, h) => r,
                _ => Readback::new(device, w, h),
            };
            gpu.present(&r.view);
            lamps.draw(&request.camera, &r.view);
            let frame = r.read(device, queue);
            readback = Some(r);
            frame
        });
        // Its probe came back with the frame (the read waited for the GPU).
        let focus = if request.probe.is_some() { gpu.probed() } else { None };
        {
            let mut s = shared.state.locked();
            if focus.is_some() {
                s.focus = focus;
            }
            match drawn {
                Ok(frame) => {
                    DRAWN.fetch_add(1, Ordering::Relaxed);
                    s.frame = Some((frame, of));
                    // (A lamp's light shows before its shadows.)
                    let was = s.shows;
                    s.shows = (if lamps.waiting() { was.0 } else { request.lit }, if lamps.behind() { was.1 } else { request.lit });
                    if s.shows.0 != was.0 {
                        s.lit_at = Some(Instant::now());
                    }
                    s.error = None;
                    checks = REDRAW_CHECKS;
                }
                Err(e) => s.error = Some(format!("{e:#}")),
            }
        }
        last = Some((request, of));
        orbiters_ui::anim::wake(&ctx);
    }
}

/// The texture the renderer presents into on the integrated GPU, and the buffer it is copied to for reading.
pub(super) struct Readback {
    pub(super) size: (u32, u32),
    texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    buffer: wgpu::Buffer,
    /// Bytes a row in the buffer (copies align rows to 256 bytes).
    row: u32,
}

impl Readback {
    pub(super) fn new(device: &wgpu::Device, w: u32, h: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("splats on the integrated GPU"), // i18n: not shown
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("splats read back"), // i18n: not shown
            size: u64::from(row) * u64::from(h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { size: (w, h), texture, view, buffer, row }
    }

    /// The presented frame, once the GPU has drawn it.
    pub(super) fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> anyhow::Result<Frame> {
        let (w, h) = self.size;
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.row), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let slice = self.buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        // Bounded (night5): a GPU that never answers is an error naming the wait, not a worker stuck for ever.
        orbiters_reconstruct::gpu::wait_for_gpu(device, "the integrated GPU's frame read-back")?; // i18n: not shown (a detail of a GPU error)
        let answer = rx.recv_timeout(std::time::Duration::from_secs(5)).map_err(|_| anyhow::anyhow!("{}", orbiters_i18n::tr!("reading the frame back: {error}", error = orbiters_i18n::tr("no answer"))))?;
        answer.map_err(|e| anyhow::anyhow!("{}", orbiters_i18n::tr!("reading the frame back: {error}", error = e)))?;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = slice.get_mapped_range().map_err(|e| anyhow::anyhow!("{}", orbiters_i18n::tr!("reading the frame back: {error}", error = format!("{e:?}"))))?;
            for row in data.chunks_exact(self.row as usize) {
                pixels.extend_from_slice(&row[..(w * 4) as usize]);
            }
        }
        self.buffer.unmap();
        Ok(Frame { size: (w, h), pixels })
    }
}

struct FrameCallback {
    shared: Arc<Shared>,
    shown: Arc<Mutex<Option<Shown>>>,
}

impl egui_wgpu::CallbackTrait for FrameCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(blit) = Blit::of(device, resources) else { return Vec::new() };
        blit.follow(device, queue);
        let Some((frame, of)) = self.shared.state.locked().frame.take() else { return Vec::new() };
        let mut shown = self.shown.locked();
        let (w, h) = frame.size;
        if shown.as_ref().is_none_or(|s| s.size != frame.size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("splats from the integrated GPU"), // i18n: not shown
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let bind_group = blit.bind_group(device, &texture.create_view(&Default::default()));
            *shown = Some(Shown { serial: super::splats::next_target(), size: frame.size, texture, bind_group, frames: 0, of });
        }
        let s = shown.as_mut().expect("made above");
        s.frames += 1;
        s.of = of;
        queue.write_texture(
            s.texture.as_image_copy(),
            &frame.pixels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let (Some(blit), Ok(shown)) = (resources.get::<Blit>(), self.shown.lock()) else { return };
        let Some(s) = shown.as_ref() else { return };
        blit.draw(pass, &s.bind_group);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_reconstruct::gaussians::{Gaussians, Seen};

    /// A wall of coloured splats two metres ahead.
    fn wall() -> Gaussians {
        let n = 400;
        Gaussians {
            means: (0..n).map(|i| [(i % 20) as f32 * 0.1 - 1.0, (i / 20) as f32 * 0.1 - 1.0, 2.0]).collect(),
            log_scales: vec![[-2.5; 3]; n],
            rotations: vec![[1.0, 0.0, 0.0, 0.0]; n],
            opacity_logits: vec![2.0; n],
            colors: (0..n).map(|i| [(i % 20) as f32 / 20.0, (i / 20) as f32 / 20.0, 0.5]).collect(),
            sky: vec![false; n],
            filter_3d: vec![0.0; n],
            seen: vec![Seen::UNKNOWN; n],
        }
    }

    #[test]
    fn the_integrated_gpu_hands_over_what_the_window_would_have_drawn() {
        // The GPU held for this test alone, the window's device on DX12 only (night5).
        let Some((wd, wq, _gpu)) = crate::gpu::testing::device("the integrated GPU's test, the window's device") else { return };
        let Ok((device, queue)) = crate::gpu::integrated_device() else { return };
        let g = wall();
        let camera = Camera::look([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, 150, 90);
        let request = Request { camera, confidence: Confidence::default(), far: FarField::default(), dof: DepthOfField::default(), probe: None, marks: 0, lit: 0 };

        // On the window's device, as the paint callback draws.
        let mut window = Gpu::renderer(wd.clone(), wq.clone());
        window.upload(&g);
        let r = Readback::new(&wd, 150, 90);
        let draw = |window: &mut Gpu| {
            window.step(&camera, BACKGROUND, Target::None, None).expect("window");
            window.present(&r.view);
            r.read(&wd, &wq).expect("window frame")
        };
        let want = draw(&mut window);

        let mut gpu = Gpu::renderer(device.clone(), queue.clone());
        gpu.upload(&g);
        let mut worker = Worker::start(&egui::Context::default(), gpu, device, queue, 0);
        let next = |worker: &mut Worker| {
            let start = std::time::Instant::now();
            loop {
                if let Some(f) = worker.shared.state.lock().unwrap().frame.take() {
                    break f;
                }
                assert!(worker.error().is_none(), "{:?}", worker.error());
                assert!(start.elapsed().as_secs() < 30, "no frame");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        worker.ask(request);
        let (frame, of) = next(&mut worker);
        assert_eq!((frame.size, of, worker.asked()), ((150, 90), 1, 1));
        assert_eq!(frame.pixels.len(), want.pixels.len());
        assert!(want.pixels.chunks(4).any(|p| p[0] > 40), "the wall shows");
        let worst = |a: &Frame, b: &Frame| a.pixels.iter().zip(&b.pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        assert!(worst(&frame, &want) <= 2, "{}", worst(&frame, &want));
        // The selection's marks reach the integrated GPU's thread: the left half of the wall hidden, its middle
        // selected, drawn there as the window draws them.
        let marks: Vec<u8> = (0..g.len()).map(|i| if i % 20 < 10 { 2 } else { u8::from(i % 20 == 12) }).collect();
        window.set_marks(&marks);
        let want_marked = draw(&mut window);
        assert!(worst(&want_marked, &want) > 40, "the marks change the picture");
        worker.set_marks(1, Arc::new(marks));
        worker.ask(Request { marks: 1, ..request });
        let (marked, of) = next(&mut worker);
        assert_eq!((of, worker.asked()), (2, 2), "a frame says which view asked for it is of");
        assert!(worst(&marked, &want_marked) <= 2, "{}", worst(&marked, &want_marked));
    }
}
