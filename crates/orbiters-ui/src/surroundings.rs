//! A small picture of the window's background as it is drawn (a scene, the glow, a person's picture, a plain ground), read back
//! from the graphics card: what lies behind something drawn in three dimensions on a page, to light it with (batch 1252, the
//! character on Home).
//!
//! It is [`crate::backdrop`]'s copy of the background's shapes, small and never painted. It is drawn again when they changed, and
//! at most every [`EVERY`] where they move by themselves; it is read a frame or two later, without waiting. Nothing is held
//! once nobody asks ([`shed`]).

use crate::backdrop::{self, BackdropCallback, BackdropResources, Composite, Look, Under};
use crate::blur::Textures;
use crate::{glass, theme};
use egui::layers::ShapeIdx;
use egui::{Context, Id, LayerId, Painter, Rect, Shape};
use egui_wgpu::wgpu;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often a background that moves is looked at.
const EVERY: Duration = Duration::from_millis(250);
/// The copy's width in pixels: a row of it is what a buffer's rows must be a multiple of. Four of them each way are one of the picture's.
const WIDE: u32 = 256;
const TALLEST: u32 = 512;
const STEP: usize = 4;

fn copy_id() -> Id {
    Id::unique("orbiters-surroundings")
}

/// The background, from the top left, in the screen's own values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
    /// What part of the window it shows, in points.
    pub area: [f32; 4],
}

const IDLE: u8 = 0;
/// The copy into the buffer is in a frame's commands.
const COPIED: u8 = 1;
const ASKED: u8 = 2;
const READABLE: u8 = 3;
const FAILED: u8 = 4;

struct Read {
    buffer: wgpu::Buffer,
    size: [u32; 2],
    area: Rect,
}

#[derive(Default)]
struct Shared {
    state: Arc<AtomicU8>,
    read: Mutex<Option<Read>>,
    /// Which of the copies was read last ([`backdrop::Backdrop::made`]).
    made: Mutex<u64>,
}

#[derive(Default)]
struct State {
    /// The background of this pass: where, and how many of the layer's shapes it is.
    ground: Option<(Rect, ShapeIdx, u64)>,
    asked: bool,
    shared: Arc<Shared>,
    picture: Option<Arc<Picture>>,
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut State) -> R) -> R {
    let state = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<State>>>(Id::unique("orbiters-surroundings-state")).clone());
    let mut state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(&mut state)
}

/// All that lies in the background layer so far is the window's background, and fills `area`. Call it once a pass, before the page.
pub fn mark(painter: &Painter, area: Rect) {
    if painter.layer_id() != LayerId::background() {
        return;
    }
    let at = painter.add(Shape::Noop);
    let pass = painter.ctx().cumulative_pass_nr();
    with(painter.ctx(), |s| s.ground = Some((area, at, pass)));
}

/// The background as it was a moment ago; none until it was read once, or where none was marked. Ask in every pass that needs it.
pub fn look(painter: &Painter, textures: &Textures) -> Option<Arc<Picture>> {
    let ctx = painter.ctx();
    let pass = ctx.cumulative_pass_nr();
    let (ground, shared, picture) = with(ctx, |s| {
        if let Some(new) = s.shared.take(ctx) {
            if s.picture.as_deref() != Some(&new) {
                s.picture = Some(Arc::new(new));
            }
        }
        let ground = s.ground.filter(|g| g.2 == pass && glass::ahead_of_copies(ctx, textures, &mut s.asked));
        (ground, s.shared.clone(), s.picture.clone())
    });
    let Some((area, at, _)) = ground.filter(|g| g.0.width() >= 1.0 && g.0.height() >= 1.0) else { return picture };
    let low = (WIDE as f32 / area.width()).min(TALLEST as f32 / area.height());
    let size = [WIDE, ((area.height() * low).ceil() as u32).clamp(1, TALLEST)];
    let page = Look { strength: 0.0, blur: 0.0, dim: 0.0, focus: Rect::NOTHING, radius: 0.0, reach: 1.0, far: 0.0, base: theme::ink_950() };
    let content = Under { layers: &[(LayerId::background(), 0..at.0)], area, low, size, base: page.base, waits: true, stand_ins: &[] }.gather_anyway(ctx, textures, copy_id());
    let composite = Composite::of(&page, area, ctx.pixels_per_point(), [1.0, 1.0]);
    let inner = BackdropCallback { id: copy_id(), content, area, size, composite, pass, now: ctx.input(|i| i.time), ground: true, every: EVERY, around: false };
    painter.add(egui_wgpu::Callback::new_paint_callback(area, Reader { inner, shared, ctx: ctx.clone() }));
    picture
}

/// What [`look`] gave last, where something looks at it in every pass; it asks for nothing.
pub fn seen(ctx: &Context) -> Option<Arc<Picture>> {
    with(ctx, |s| s.picture.clone())
}

/// Gives back what looking at the background takes: nobody asks any more.
pub fn shed(ctx: &Context, textures: &Textures) {
    with(ctx, |s| (s.shared, s.picture) = Default::default());
    backdrop::release(textures, copy_id());
}

impl Shared {
    /// What came back, once; and asks for what was copied in a frame before this one.
    fn take(&self, ctx: &Context) -> Option<Picture> {
        let mut read = self.read.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match self.state.load(Ordering::Acquire) {
            COPIED => {
                self.state.store(ASKED, Ordering::Release);
                let (state, ctx) = (self.state.clone(), ctx.clone());
                read.as_ref()?.buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                    state.store(if r.is_ok() { READABLE } else { FAILED }, Ordering::Release);
                    ctx.request_repaint();
                });
                None
            }
            READABLE => {
                let r = read.as_ref()?;
                let picture = r.buffer.slice(..).get_mapped_range().ok().map(|b| smaller(&b, r.size, r.area));
                r.buffer.unmap();
                self.state.store(IDLE, Ordering::Release);
                picture
            }
            // (A card that was lost: the next copy has a buffer of its own.)
            FAILED => {
                *read = None;
                self.state.store(IDLE, Ordering::Release);
                None
            }
            _ => None,
        }
    }
}

/// The mean of each [`STEP`] by [`STEP`] pixels.
fn smaller(bytes: &[u8], [w, h]: [u32; 2], area: Rect) -> Picture {
    let (w, h) = (w as usize, h as usize);
    let (width, height) = (w.div_ceil(STEP), h.div_ceil(STEP));
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (mut sum, mut n) = ([0u32; 4], 0);
            for row in (y * STEP)..((y + 1) * STEP).min(h) {
                for p in bytes[(row * w + x * STEP) * 4..(row * w + ((x + 1) * STEP).min(w)) * 4].chunks_exact(4) {
                    (0..4).for_each(|c| sum[c] += u32::from(p[c]));
                    n += 1;
                }
            }
            pixels.push(sum.map(|s| (s / n.max(1)) as u8));
        }
    }
    Picture { width, height, pixels, area: [area.min.x, area.min.y, area.max.x, area.max.y] }
}

struct Reader {
    inner: BackdropCallback,
    shared: Arc<Shared>,
    ctx: Context,
}

impl egui_wgpu::CallbackTrait for Reader {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let commands = self.inner.prepare(device, queue, screen, encoder, resources);
        let copy = resources.get::<BackdropResources>().and_then(|r| r.backdrops.get(&self.inner.id));
        let Some((texture, made)) = copy.and_then(|b| Some((b.content()?, b.made))) else { return commands };
        let mut last = self.shared.made.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last == made || self.shared.state.load(Ordering::Acquire) != IDLE {
            return commands;
        }
        *last = made;
        let size = [texture.width(), texture.height()];
        let mut read = self.shared.read.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if read.as_ref().is_none_or(|r| r.size != size) {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("orbiters surroundings"), // i18n: not shown (names a graphics debugger shows)
                size: u64::from(size[0] * 4) * u64::from(size[1]),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            *read = Some(Read { buffer, size, area: self.inner.area });
        }
        let Some(read) = read.as_mut() else { return commands };
        read.area = self.inner.area;
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &read.buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: None } },
            texture.size(),
        );
        self.shared.state.store(COPIED, Ordering::Release);
        self.ctx.request_repaint();
        commands
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, _pass: &mut wgpu::RenderPass<'static>, _resources: &egui_wgpu::CallbackResources) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Color32};

    /// What lies behind the page is seen as it is drawn, what the page paints over it is not; it is read again only when it changed.
    #[test]
    fn the_background_is_read_as_it_is_drawn_and_only_when_it_changed() {
        let Ok(mut gpu) = crate::offscreen::Offscreen::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let ctx = Context::default();
        crate::install(&ctx);
        let textures = gpu.textures().clone();
        let mut run = |frames: usize, left: Color32| {
            let mut seen = None;
            for _ in 0..frames {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640.0, 400.0))), ..Default::default() };
                gpu.frame(
                    &ctx,
                    input,
                    |ui| {
                        let full = ui.max_rect();
                        ui.painter().rect_filled(full, 0.0, Color32::from_rgb(20, 60, 200));
                        ui.painter().rect_filled(Rect::from_min_size(full.min, vec2(320.0, 400.0)), 0.0, left);
                        mark(ui.painter(), full);
                        ui.painter().rect_filled(Rect::from_min_size(pos2(200.0, 100.0), vec2(200.0, 200.0)), 8.0, Color32::WHITE);
                        seen = look(ui.painter(), &textures);
                    },
                    true,
                )
                .expect("a frame");
            }
            seen
        };
        let first = run(6, Color32::from_rgb(200, 40, 10)).expect("read by now");
        assert_eq!((first.width, first.height, first.area), (64, 40, [0.0, 0.0, 640.0, 400.0]));
        let near = |p: [u8; 4], to: [u8; 3]| (0..3).all(|c| p[c].abs_diff(to[c]) <= 2);
        for (x, to) in [(5, [200, 40, 10]), (28, [200, 40, 10]), (58, [20, 60, 200])] {
            assert!(near(first.pixels[20 * 64 + x], to), "{x}: {:?}", first.pixels[20 * 64 + x]);
        }
        let same = run(4, Color32::from_rgb(200, 40, 10)).unwrap();
        assert!(Arc::ptr_eq(&first, &same));
        std::thread::sleep(Duration::from_millis(40));
        let other = run(8, Color32::from_rgb(10, 200, 10)).unwrap();
        assert!(near(other.pixels[20 * 64 + 5], [10, 200, 10]), "{:?}", other.pixels[20 * 64 + 5]);
        shed(&ctx, &textures);
        assert!(backdrop::held(&textures, copy_id()).is_none());
    }
}
