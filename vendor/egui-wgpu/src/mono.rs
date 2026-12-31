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
    static REFUSED: RefCell<Refused> = RefCell::default();
}

/// What this thread paints from now on.
pub fn set(mono: Option<Mono>) {
    NOW.with(|n| *n.borrow_mut() = mono);
}

/// What this thread paints now.
pub fn now() -> Option<Mono> {
    NOW.with(|n| n.borrow().clone())
}

#[derive(Default)]
struct Refused {
    until: Option<std::time::Instant>,
    times: u32,
    news: Option<wgpu::Error>,
}

/// What was refused on this thread since the last call: the one colour's pipeline, and why.
pub fn take_refused() -> Option<(&'static str, wgpu::Error)> {
    REFUSED.with(|r| r.borrow_mut().news.take()).map(|e| ("one colour", e))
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
    fn try_new(device: &wgpu::Device, format: wgpu::TextureFormat, options: crate::RendererOptions, groups: [&wgpu::BindGroupLayout; 2], color: [u8; 3]) -> Option<Self> {
        if REFUSED.with(|r| r.borrow().until.is_some_and(|t| std::time::Instant::now() < t)) {
            return None;
        }
        let scopes = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::OutOfMemory, wgpu::ErrorFilter::Internal].map(|f| device.push_error_scope(f));
        let made = Self::new(device, format, options, groups, color);
        // (wgpu notes an error in its scope as it happens: nothing is waited for.)
        let mut errors = scopes.into_iter().rev().filter_map(|s| answer(s.pop()));
        let first = errors.next();
        errors.for_each(drop);
        REFUSED.with(|r| {
            let r = &mut *r.borrow_mut();
            let Some(error) = first else {
                *r = Refused::default();
                return Some(made);
            };
            r.until = Some(std::time::Instant::now() + std::time::Duration::from_secs((5 << r.times.min(6)).min(300)));
            if r.times == 0 {
                r.news = Some(error);
            }
            r.times += 1;
            None
        })
    }

    /// Before a frame is painted: made, given its colour or let go, as is asked for now.
    pub(crate) fn follow(this: &mut Option<Self>, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, options: crate::RendererOptions, groups: [&wgpu::BindGroupLayout; 2]) {
        let Some(color) = color() else {
            *this = None;
            return;
        };
        if this.is_none() {
            *this = Self::try_new(device, format, options, groups, color);
        }
        let Some(mine) = this else { return };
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
