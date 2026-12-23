//! A capture's 3D view drawn straight to the screen on a Mac: its pictures go from the GPU into a Core Animation layer that lies in the page's own window, under
//! the page's picture, which leaves a hole there ([`super::desktop_mac`]). Nothing of a picture passes through memory, and the page is not painted again for one:
//! a page painted anew for each of them held a drag to a few pictures a second (batch 1222).
//!
//! The layer is this view's own and goes with it: with the pictures it holds, its thread and its GPU device ([`super::sheet_view`]).

use eframe::wgpu;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, Encode, Encoding};
use std::sync::atomic::{AtomicBool, Ordering};

#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateWithName(name: &objc2_core_foundation::CFString) -> ColorSpace;
    fn CGColorSpaceRelease(space: ColorSpace);
    static kCGColorSpaceSRGB: &'static objc2_core_foundation::CFString;
}

/// A `CGColorSpaceRef`, as the layer's setter names its type.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct ColorSpace(*const std::ffi::c_void);

// SAFETY: the pointer CGColorSpaceRef is, whose encoding this is.
unsafe impl Encode for ColorSpace {
    const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGColorSpace", &[]));
}

/// The view's stage where no splat covers: as the page paints it ([`super::panels`]' own).
const STAGE: [f32; 3] = [22.0 / 255.0, 26.0 / 255.0, 31.0 / 255.0];

/// Core Animation's changes inside, at once and with none of its own animations.
pub fn at_once<T>(change: impl FnOnce() -> T) -> T {
    // SAFETY: plain calls of CATransaction's class, in pairs.
    unsafe {
        let () = msg_send![class!(CATransaction), begin];
        let () = msg_send![class!(CATransaction), setDisableActions: true];
        let out = change();
        let () = msg_send![class!(CATransaction), commit];
        out
    }
}

/// The layer (a `CAMetalLayer`). Made and laid in its window by the main thread; drawn into by the view's.
pub struct LiveLayer {
    layer: Retained<AnyObject>,
    /// It lies in a window that shows. (A layer in none takes pictures all the same: a view would go on drawing for nobody.)
    laid: AtomicBool,
}

// SAFETY: a CAMetalLayer hands out its drawables on any thread (Apple's own way of drawing off the main one); what else is asked of it here, its place in the
// window and its size on it, is asked by the main thread alone.
unsafe impl Send for LiveLayer {}
// SAFETY: as above.
unsafe impl Sync for LiveLayer {}

impl LiveLayer {
    pub fn new() -> Option<Self> {
        // SAFETY: the class's own constructor, which gives an object of its own or none.
        let layer: Option<Retained<AnyObject>> = unsafe { msg_send![class!(CAMetalLayer), layer] };
        layer.map(|layer| Self { layer, laid: AtomicBool::new(false) })
    }

    pub fn laid(&self) -> bool {
        self.laid.load(Ordering::Acquire)
    }

    /// Its window says whether it lies in it now.
    pub fn set_laid(&self, laid: bool) {
        self.laid.store(laid, Ordering::Release);
    }

    pub fn object(&self) -> &AnyObject {
        &self.layer
    }
}

/// What came of giving the screen a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Given {
    Shown,
    /// Its window is covered or away: macOS takes none now.
    Hidden,
}

/// The layer as the GPU has it: its pictures, and the pass that puts the view's own on them.
pub struct Screen {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    says: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// What the splats are drawn on, as large as the layer; a view of less is drawn in its top left.
    drawn: Option<Drawn>,
    /// Kept last: the surface is of it.
    layer: std::sync::Arc<LiveLayer>,
}

struct Drawn {
    size: [u32; 2],
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
}

const BLIT: &str = r"
struct Says { part: vec2<f32>, gamma: f32, pad: f32, stage: vec4<f32> }
@group(0) @binding(0) var<uniform> says: Says;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var between: sampler;

struct Corner { @builtin(position) at: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex
fn corner(@builtin(vertex_index) i: u32) -> Corner {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: Corner;
    out.at = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    out.uv = p;
    return out;
}

@fragment
fn pixel(in: Corner) -> @location(0) vec4<f32> {
    let half = 0.5 / vec2<f32>(textureDimensions(picture));
    let c = textureSampleLevel(picture, between, clamp(in.uv * says.part, half, says.part - half), 0.0);
    // Premultiplied: lifted by its own colour, then over the stage.
    var own = c.rgb / max(c.a, 0.001);
    own = pow(clamp(own, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(says.gamma));
    return vec4<f32>(own * c.a + says.stage.rgb * (1.0 - c.a), 1.0);
}
";

impl Screen {
    /// The layer for the pictures of `device`, which is of `instance` and `adapter`.
    pub fn new(instance: &wgpu::Instance, adapter: &wgpu::Adapter, device: &wgpu::Device, queue: &wgpu::Queue, layer: std::sync::Arc<LiveLayer>) -> anyhow::Result<Self> {
        let raw: *const AnyObject = layer.object();
        // SAFETY: a CAMetalLayer, kept for as long as the surface (`layer`, dropped after it).
        let surface = unsafe { instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(raw.cast_mut().cast())) }?;
        // The values as they are: the splats' pictures hold encoded sRGB, and so does the screen's.
        let format = wgpu::TextureFormat::Bgra8Unorm;
        anyhow::ensure!(surface.get_capabilities(adapter).formats.contains(&format), "the layer takes no {format:?}"); // i18n: not shown (the log)
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("live view"), source: wgpu::ShaderSource::Wgsl(BLIT.into()) }); // i18n: not shown (a GPU debug label)
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("live view"), // i18n: not shown (a GPU debug label)
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("corner"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("pixel"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let says = device.create_buffer(&wgpu::BufferDescriptor { label: Some("live view says"), size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }); // i18n: not shown (a GPU debug label)
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        Ok(Self { surface, device: device.clone(), queue: queue.clone(), format, pipeline, says, sampler, drawn: None, layer })
    }

    /// What the splats are drawn on, for a layer of `size` pixels.
    pub fn target(&mut self, size: [u32; 2]) -> &wgpu::TextureView {
        if self.drawn.as_ref().is_none_or(|d| d.size != size) {
            self.drawn = None;
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: self.format,
                color_space: wgpu::SurfaceColorSpace::Auto,
                width: size[0],
                height: size[1],
                // At the display's own pace.
                present_mode: wgpu::PresentMode::Fifo,
                // One waits while one shows: what the hand does is seen at the next of the display's frames.
                desired_maximum_frame_latency: 1,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: Vec::new(),
            };
            at_once(|| {
                self.surface.configure(&self.device, &config);
                // SAFETY: Core Graphics' own calls, the object made here released once; the layer keeps what it is given.
                unsafe {
                    let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
                    // (with none, the picture's colours are the display's own: too strong on a wide one, beside the page's)
                    let () = msg_send![self.layer.object(), setColorspace: space];
                    CGColorSpaceRelease(space);
                }
            });
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("live view"), // i18n: not shown (a GPU debug label)
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("live view"), // i18n: not shown (a GPU debug label)
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.says.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            self.drawn = Some(Drawn { size, view, bind });
        }
        &self.drawn.as_ref().expect("made above").view
    }

    /// Whether macOS takes a picture now, asked before one is drawn after it took none.
    pub fn takes(&self) -> bool {
        matches!(self.surface.get_current_texture(), wgpu::CurrentSurfaceTexture::Success(_) | wgpu::CurrentSurfaceTexture::Suboptimal(_))
    }

    /// Gives the screen what was drawn in the top left `part` pixels of [`Screen::target`], its tones lifted by `gamma` (1: as they are).
    pub fn give(&mut self, part: [u32; 2], gamma: f32) -> anyhow::Result<Given> {
        let Some(drawn) = &self.drawn else { return Ok(Given::Hidden) };
        let picture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(p) | wgpu::CurrentSurfaceTexture::Suboptimal(p) => p,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return Ok(Given::Hidden),
            other => anyhow::bail!("the layer gave no picture to draw in: {other:?}"), // i18n: not shown (the log)
        };
        let says = [part[0] as f32 / drawn.size[0] as f32, part[1] as f32 / drawn.size[1] as f32, gamma, 0.0, STAGE[0], STAGE[1], STAGE[2], 1.0];
        self.queue.write_buffer(&self.says, 0, &says.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        let view = picture.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("live view"), // i18n: not shown (a GPU debug label)
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &drawn.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(picture);
        Ok(Given::Shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pass that puts the view on the layer: its part of the picture fills the screen, what no splat covers is the stage, a dark one is lifted, and what is
    /// seen through half stays so.
    #[test]
    fn what_was_drawn_fills_the_layer_over_the_stage() {
        let instance = super::super::super::worlds::render::instance();
        let (adapter, device, queue) = super::super::super::worlds::render::device_of(&instance, None, false).expect("every Mac has Metal");
        let layer = std::sync::Arc::new(LiveLayer::new().expect("a layer"));
        let mut screen = Screen::new(&instance, &adapter, &device, &queue, layer).expect("the layer takes our pictures");
        // A layer in no window takes pictures as one on screen does.
        let _ = screen.target([64, 32]);
        assert!(screen.takes());
        assert_eq!(screen.give([64, 32], 1.0).unwrap(), Given::Shown);
        // Another size: made anew, and it goes on.
        let _ = screen.target([32, 32]);
        assert_eq!(screen.give([16, 16], 0.7).unwrap(), Given::Shown);
    }
}
