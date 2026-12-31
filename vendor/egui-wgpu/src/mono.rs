//! Orbiters - N4N0: pictures drawn in one colour (the window's retro theme). What is asked for is said by the thread that
//! draws, between a frame's shapes and its painting ([`set`]): egui's output has no room for it. Nothing of this exists on the
//! GPU until it is asked for, and it goes when it no longer is.

use epaint::TextureId;
use std::cell::RefCell;
use std::collections::HashSet;
use wgpu::util::BufferInitDescriptor;

/// Pictures in one colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mono {
    pub color: [u8; 3],
    /// Textures drawn as they are all the same: a logo already tinted, a colour the person is choosing.
    pub keep: HashSet<TextureId>,
}

thread_local! {
    static NOW: RefCell<Option<Mono>> = const { RefCell::new(None) };
}

/// What this thread paints from now on.
pub fn set(mono: Option<Mono>) {
    NOW.with(|n| *n.borrow_mut() = mono);
}

/// What this thread paints now.
pub fn now() -> Option<Mono> {
    NOW.with(|n| n.borrow().clone())
}

/// What a renderer paints in one colour with, once it is asked for; and what became of it where the GPU refused it.
#[derive(Default)]
pub(crate) struct Mine {
    pub(crate) painter: Option<Painter>,
    until: Option<std::time::Instant>,
    /// Refused so many times in a row.
    times: u32,
    /// Refused for good.
    gone: bool,
    news: Option<News>,
    /// Has a frame drawn, in which the news are taken: a window nothing moves in draws none by itself.
    wake: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Mine {
    fn tell(&mut self, news: News) {
        self.news = Some(news);
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

/// A frame asked for at a time may come this much before it.
const EARLY: std::time::Duration = std::time::Duration::from_millis(100);

/// What became of a renderer's one colour.
pub struct News {
    /// Why it was refused; none: it is there after all.
    pub error: Option<wgpu::Error>,
    /// How many times it was asked for again.
    pub times: u32,
    /// In how long it is asked for the next time.
    pub next: std::time::Duration,
}

impl crate::Renderer {
    /// `wake` is called while a frame is painted, when there is something to take ([`Self::take_mono_news`]).
    pub fn on_mono_news(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.mono.wake = Some(Box::new(wake));
    }

    pub fn has_mono_news(&self) -> bool {
        self.mono.news.is_some()
    }

    /// What became of it since the last call. `short`: whether a refusal was for want of memory; for another reason it is not asked for again.
    pub fn take_mono_news(&mut self, short: impl FnOnce(&wgpu::Error) -> bool) -> Option<News> {
        let news = self.mono.news.take()?;
        self.mono.gone |= news.error.as_ref().is_some_and(|e| !short(e));
        Some(news)
    }
}

/// What a future that is ready says.
fn answer<T>(f: impl Future<Output = Option<T>>) -> Option<T> {
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => None,
    }
}

/// Whether the texture `id` is drawn in one colour now. (egui's own atlas, its first texture, holds the letters: never.)
fn wanted(id: TextureId) -> bool {
    id != TextureId::default() && NOW.with(|n| n.borrow().as_ref().is_some_and(|m| !m.keep.contains(&id)))
}

fn color() -> Option<[u8; 3]> {
    NOW.with(|n| n.borrow().as_ref().map(|m| m.color))
}

/// The pipeline of [`Mono`] and its colour.
pub(crate) struct Painter {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    color: [u8; 3],
}

fn floats(c: [u8; 3]) -> [f32; 4] {
    [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0, 1.0]
}

impl Painter {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, options: crate::RendererOptions, groups: [&wgpu::BindGroupLayout; 2], color: [u8; 3]) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("orbiters_mono"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let buffer = crate::buffer_init(
            device,
            &BufferInitDescriptor { label: Some("orbiters_mono"), contents: bytemuck::cast_slice(&floats(color)), usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST },
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbiters_mono"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbiters_mono"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("egui.wgsl"), include_str!("mono.wgsl")).into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbiters_mono"),
            bind_group_layouts: &[Some(groups[0]), Some(groups[1]), Some(&layout)],
            immediate_size: 0,
        });
        let entry = if format.is_srgb() { "fs_mono_linear_framebuffer" } else { "fs_mono_gamma_framebuffer" };
        let pipeline = crate::renderer::pipeline(device, "orbiters_mono", &pipeline_layout, &module, entry, format, options);
        Self { pipeline, buffer, group, color }
    }

    /// [`Self::new`] under error scopes: one refused pipeline in the pass would cost the window its whole frame. Asked for again after a pause
    /// that grows; the pictures keep their own colours until then.
    fn try_new(mine: &mut Mine, device: &wgpu::Device, format: wgpu::TextureFormat, options: crate::RendererOptions, groups: [&wgpu::BindGroupLayout; 2], color: [u8; 3]) -> Option<Self> {
        if mine.gone || mine.until.is_some_and(|t| std::time::Instant::now() + EARLY < t) {
            return None;
        }
        let scopes = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::OutOfMemory, wgpu::ErrorFilter::Internal].map(|f| device.push_error_scope(f));
        let made = Self::new(device, format, options, groups, color);
        // (wgpu notes an error in its scope as it happens: nothing is waited for.)
        let mut errors = scopes.into_iter().rev().filter_map(|s| answer(s.pop()));
        let first = errors.next();
        errors.for_each(drop);
        let times = mine.times;
        let Some(error) = first else {
            (mine.times, mine.until) = (0, None);
            if times > 0 {
                mine.tell(News { error: None, times, next: Default::default() });
            }
            return Some(made);
        };
        let next = std::time::Duration::from_secs((5 << times.min(6)).min(300));
        (mine.times, mine.until) = (times + 1, Some(std::time::Instant::now() + next));
        mine.tell(News { error: Some(error), times, next });
        None
    }

    /// Before a frame is painted: made, given its colour or let go, as is asked for now.
    pub(crate) fn follow(this: &mut Mine, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, options: crate::RendererOptions, groups: [&wgpu::BindGroupLayout; 2]) {
        let Some(color) = color() else {
            this.painter = None;
            return;
        };
        if this.painter.is_none() {
            this.painter = Self::try_new(this, device, format, options, groups, color);
        }
        let Some(mine) = &mut this.painter else { return };
        if mine.color != color {
            queue.write_buffer(&mine.buffer, 0, bytemuck::cast_slice(&floats(color)));
            mine.color = color;
        }
    }

    /// Set for the texture `id`, when it is one to draw so. Says whether it was.
    pub(crate) fn begin(this: &Option<Self>, pass: &mut wgpu::RenderPass<'static>, id: TextureId) -> bool {
        let Some(mine) = this.as_ref().filter(|_| wanted(id)) else { return false };
        pass.set_pipeline(&mine.pipeline);
        pass.set_bind_group(2, &mine.group, &[]);
        true
    }
}
