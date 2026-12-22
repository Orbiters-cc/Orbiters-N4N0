//! The cube's pictures drawn on the GPU: the capture's splats through the splat renderer of the 3D view
//! (`orbiters_reconstruct::gpu::Gpu`, with the viewer's guards), one off-axis camera per face and eye
//! ([`super::stereo::Cube::camera`]), each picture copied into its half of the face's side-by-side texture.

use super::catalog::Capture;
use super::opening::{self, Opening};
use super::stereo::{Cube, Cut, Placement, PlayCamera, V3};
use orbiters_i18n::tr;
use eframe::wgpu;
use orbiters_reconstruct::gpu::{block_on, Gpu};
use std::time::Instant;

/// What shows where no splat covers and the capture has no sky map: its horizon's colour, else this.
const BACKGROUND: [f32; 3] = [0.02, 0.02, 0.025];

/// A wgpu device on the GPU with DXGI adapter LUID `luid` (the headset's), of [`BACKENDS`]; any high-performance GPU
/// without one (the offline review).
pub fn device(luid: Option<u64>) -> anyhow::Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    device_with(luid, false)
}

/// The 3D pictures' instance: wgpu's usual flags less its check of indirect dispatches (batch 1229, kernels). That check is a compute pass
/// of its own and a barrier before each of the sort's sixteen indirect dispatches an eye, a fixed cost whatever the picture; the counts
/// it would check are written by scan.wgsl's `total`, which clamps them to the limit, and no kernel of a viewer reads
/// `num_workgroups` in an indirect dispatch (D3D12 reports zeros there without the check: common.wgsl `counted_index`).
pub fn picture_flags() -> wgpu::InstanceFlags {
    wgpu::InstanceFlags::default().difference(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL)
}

/// What the 3D pictures are drawn with here: Direct3D 12 on Windows (SteamVR's textures are shared with it), Metal on a Mac, Vulkan elsewhere.
/// (A Mac was asked for Vulkan, which it has none of: every 3D view of the overlay ended in "no GPU adapter" there, batch 1222.)
pub const BACKENDS: wgpu::Backends = if cfg!(windows) {
    wgpu::Backends::DX12
} else if cfg!(target_vendor = "apple") {
    wgpu::Backends::METAL
} else {
    wgpu::Backends::VULKAN
};

/// The 3D pictures' instance ([`BACKENDS`], [`picture_flags`]).
pub fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor { backends: BACKENDS, flags: picture_flags(), ..wgpu::InstanceDescriptor::new_without_display_handle() })
}

/// [`device`], with GPU timestamps when `timed` and the adapter has them (batch 1229 M: the bench, and Settings' "3D picture timings"). Not
/// timed, the device is asked for exactly what [`device`] asks: no feature, so no query can exist on it.
pub fn device_with(luid: Option<u64>, timed: bool) -> anyhow::Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    device_of(&instance(), luid, timed)
}

/// [`device_with`], of an instance of the caller's: what is drawn straight to a screen needs its surface and its device of one.
pub fn device_of(instance: &wgpu::Instance, luid: Option<u64>, timed: bool) -> anyhow::Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let adapters = block_on(instance.enumerate_adapters(BACKENDS));
    let adapter = match luid {
        Some(luid) => adapters.into_iter().find(|a| adapter_luid(a) == Some(luid)).ok_or_else(|| orbiters_core::app_log::fault("the headset's GPU is not an adapter", None, tr("the headset's GPU is not among wgpu's adapters")))?, // i18n: not shown (the log)
        None => {
            block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }))
                .map_err(|e| orbiters_core::app_log::fault("no GPU adapter", None, tr!("no GPU adapter: {error}", error = e)))? // i18n: not shown (the log)
        }
    };
    let stamps = if timed { adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) } else { wgpu::Features::empty() };
    let desc = wgpu::DeviceDescriptor {
        label: Some("3d-worlds"),
        required_features: stamps,
        required_limits: adapter.limits(),
        // As the window's (batch 1130 O): small blocks, and what is larger in an allocation of its own, given back whole.
        memory_hints: crate::gpu::WINDOW_MEMORY,
        ..Default::default()
    };
    let (device, queue) = block_on(adapter.request_device(&desc)).map_err(|e| orbiters_core::app_log::fault("GPU device refused", None, tr!("GPU device: {error}", error = e)))?; // i18n: not shown (the log)
    Ok((adapter, device, queue))
}

/// A process's GPU scheduling class (`D3DKMT_SCHEDULINGPRIORITYCLASS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuClass {
    Idle = 0,
    BelowNormal = 1,
    Normal = 2,
    AboveNormal = 3,
}

/// This process's GPU scheduling class (`D3DKMTSetProcessSchedulingPriorityClass`, gdi32): every device of it, the overlay's D3D11 hand-over
/// and the window included. Below normal while a 3D picture shows (batch 1229 budget, after M's probe: a GPU-bound game missed 27-33 % of
/// its frames beside our batches against 52 % at normal). Elsewhere than on Windows, nothing.
#[cfg(windows)]
pub fn set_gpu_class(class: GpuClass) -> anyhow::Result<()> {
    use anyhow::Context as _;
    use windows::core::s;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: gdi32's export of this name has this signature (d3dkmthk.h): a process handle and the class, an NTSTATUS back.
    unsafe {
        let gdi = LoadLibraryA(s!("gdi32.dll"))?;
        let f = GetProcAddress(gdi, s!("D3DKMTSetProcessSchedulingPriorityClass")).context("gdi32 has no D3DKMTSetProcessSchedulingPriorityClass")?; // i18n: not shown (the log)
        let set: unsafe extern "system" fn(windows::Win32::Foundation::HANDLE, i32) -> i32 = std::mem::transmute(f);
        let status = set(GetCurrentProcess(), class as i32);
        anyhow::ensure!(status == 0, "D3DKMTSetProcessSchedulingPriorityClass({class:?}): NTSTATUS {status:#x}"); // i18n: not shown (the log)
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_gpu_class(_: GpuClass) -> anyhow::Result<()> {
    Ok(())
}

/// The DXGI adapter LUID of a wgpu adapter (DX12 only), as one number (high part above the low one).
pub fn adapter_luid(adapter: &wgpu::Adapter) -> Option<u64> {
    #[cfg(windows)]
    {
        // SAFETY: a read-only query of the adapter's DXGI object.
        unsafe {
            let hal = adapter.as_hal::<wgpu::hal::api::Dx12>()?;
            let desc = hal.as_raw().GetDesc1().ok()?;
            Some(((desc.AdapterLuid.HighPart as u32 as u64) << 32) | desc.AdapterLuid.LowPart as u64)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = adapter;
        None
    }
}

/// Draws a capture's faces into textures.
pub struct FaceRenderer {
    /// What is drawn, where marks leave the rest out.
    clipped: Option<Cut>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    gpu: Gpu,
    /// One eye's picture of a face, before it is copied into its half.
    scratch: Option<(u32, wgpu::Texture, wgpu::TextureView)>,
    /// Each face's latest pictures (both eyes): what new pictures are drawn into, then copied to SteamVR's texture.
    masters: Vec<wgpu::Texture>,
    /// Each eye's wide view, and the pass that resamples it into the faces. Made once [`FaceRenderer::wide_room`] large and each view drawn in
    /// its top left, `wide_size` of it (batch 1229 budget: the density follows a GPU budget without a texture made a batch).
    wide: [Option<(wgpu::Texture, wgpu::TextureView)>; 2],
    wide_size: [(u32, u32); 2],
    wide_room: (u32, u32),
    /// How much the resample pass lifts the edges of views drawn below the preset's density (0: as drawn; see resample.wgsl).
    pub sharpen: f32,
    /// A cube switch's face drawn at half resolution ([`FaceRenderer::render_backdrop`]).
    backdrop: Option<(wgpu::Texture, wgpu::TextureView)>,
    resample: Resample,
    background: [f32; 3],
    /// What the splats leave shows what is behind the picture: a capture standing small in the room.
    transparent: bool,
    total: usize,
    /// The camera of the last view drawn (a bench's diagnostics).
    pub last_camera: Option<orbiters_reconstruct::camera::Camera>,
    overflows_seen: u32,
}

/// The compute pass that writes a wide view's pixels into a face's texels it covers (a homography per face and eye),
/// leaving the others as they were.
struct Resample {
    pipeline: wgpu::ComputePipeline,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
}

/// The uniforms' slots: a dispatch each in one batch (six faces, two eyes).
const RESAMPLE_SLOTS: u64 = 12;
const RESAMPLE_SLOT: u64 = 256;
/// A face's own picture read texel for texel.
const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

const RESAMPLE_WGSL: &str = include_str!("resample.wgsl");

impl Resample {
    fn new(device: &wgpu::Device) -> Self {
        let module = device
            .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("3d-worlds resample"), source: wgpu::ShaderSource::Wgsl(RESAMPLE_WGSL.into()) }); // i18n: not shown (a GPU debug label)
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("3d-worlds resample"), // i18n: not shown (a GPU debug label)
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("3d-worlds wide"), // i18n: not shown (a GPU debug label)
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("3d-worlds resample uniforms"), // i18n: not shown (a GPU debug label)
            size: RESAMPLE_SLOTS * RESAMPLE_SLOT,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, sampler, uniforms }
    }
}

/// Each splat's mark for `cut` (the shader's: 0 drawn whole, 2 not drawn, 128 whole to 255 nothing on its soft edge).
fn marks_of(cut: &Cut, means: &[V3]) -> Vec<u8> {
    means
        .iter()
        .map(|m| {
            let t = cut.gone(*m);
            if t >= 1.0 {
                2
            } else if t <= 0.0 {
                0
            } else {
                128 + (t * 127.0) as u8
            }
        })
        .collect()
}

impl FaceRenderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let gpu = Gpu::renderer(device.clone(), queue.clone());
        let resample = Resample::new(&device);
        Self {
            clipped: None,
            transparent: false,
            device,
            queue,
            gpu,
            scratch: None,
            masters: Vec::new(),
            wide: [None, None],
            wide_size: [(0, 0); 2],
            wide_room: (0, 0),
            sharpen: 0.0,
            backdrop: None,
            resample,
            background: BACKGROUND,
            total: 0,
            last_camera: None,
            overflows_seen: 0,
        }
    }

    /// Only what `cut` draws is drawn ([`Cut`]: a round in the room, all behind a near edge in a panel's hole), its edge fading. `None`, all of them
    /// again. Asked with each batch, read again when it changed enough to see. On this thread, as a capture has millions: the marks themselves cost a
    /// frame nothing (`Gpu::set_marks`).
    pub fn clip(&mut self, clip: Option<&(Cut, std::sync::Arc<Capture>)>) {
        let Some((cut, capture)) = clip else {
            if self.clipped.take().is_some() {
                self.gpu.count = self.total;
                self.gpu.set_marks(&[]);
            }
            return;
        };
        if self.clipped.is_some_and(|c| c.same_as(cut)) {
            return;
        }
        self.clipped = Some(*cut);
        let marks = marks_of(cut, &capture.gaussians.means);
        self.gpu.count = self.total;
        self.gpu.set_marks(&marks);
    }

    /// Uploads `capture`'s splats and sky map (the first ones drawn at most later: [`FaceRenderer::render`]'s count).
    pub fn load(&mut self, capture: &Capture) -> anyhow::Result<()> {
        self.gpu.upload(&capture.gaussians);
        self.clipped = None;
        self.gpu.set_sky(capture.sky.as_ref().map(|s| (s.width, s.rgb.as_slice())))?;
        self.background = capture.sky.as_ref().map(|s| s.horizon()).or_else(|| orbiters_reconstruct::sky::horizon(&capture.gaussians)).unwrap_or(BACKGROUND);
        self.total = capture.gaussians.len();
        self.transparent = false;
        Ok(())
    }

    /// Whether views skip the cells of the capture they cannot show (orbiters_reconstruct::cull; on): benches compare without.
    pub fn set_culling(&mut self, on: bool) {
        self.gpu.cull = on;
    }

    /// Of the last view drawn: the splats in the cells it showed, and all of them (orbiters_reconstruct::cull).
    pub fn last_view_cells(&self) -> (usize, usize) {
        self.gpu.culled.get()
    }

    /// The renderer's sort room (entries) and the splats its buffers hold ([`orbiters_reconstruct::gpu::Gpu::capacities`]).
    pub fn capacities(&self) -> (usize, usize) {
        self.gpu.capacities()
    }

    /// What was just loaded shows with nothing around it, no sky and no background.
    pub fn make_transparent(&mut self) -> anyhow::Result<()> {
        self.gpu.set_sky(None)?;
        self.background = [0.0; 3];
        self.transparent = true;
        Ok(())
    }

    fn present_on(gpu: &orbiters_reconstruct::gpu::Gpu, transparent: bool, view: &wgpu::TextureView) {
        if transparent {
            gpu.present_alpha(view);
        } else {
            gpu.present(view);
        }
    }

    fn scratch(&mut self, width: u32) -> &wgpu::TextureView {
        if self.scratch.as_ref().is_none_or(|s| s.0 != width) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("3d-worlds eye picture"), // i18n: not shown (a GPU debug label)
                size: wgpu::Extent3d { width, height: width, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                // Read by the resample pass when a backdrop goes under it.
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.scratch = Some((width, texture, view));
        }
        &self.scratch.as_ref().expect("made above").2
    }

    /// Draws face `face` of `cube` for the eye at `eye` (`eye_index` 0 left, 1 right) into its half of `target` (a
    /// texture twice the cube's width across), the first `count` splats only.
    pub fn render(
        &mut self,
        cube: &Cube,
        placement: &Placement,
        eye: V3,
        eye_index: usize,
        face: usize,
        count: usize,
        target: &wgpu::Texture,
    ) -> anyhow::Result<()> {
        let width = cube.width();
        let camera = cube.camera(face, eye, placement);
        self.gpu.count = count.min(self.total);
        if self.gpu.count == 0 {
            // Nothing shows yet: the background alone, as the renderer would draw it with no splat.
            self.gpu.count = 1.min(self.total);
        }
        // Drawn straight into the eye's picture (batch 1229, kernels: one pass for the forward, the sky and the present).
        let view = self.scratch(width).clone();
        self.last_camera = Some(camera);
        self.gpu.draw(&camera, self.background, &view, self.transparent)?;
        let (_, texture, _) = self.scratch.as_ref().expect("made above");
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.gpu.timed_copies(&mut enc, "copy", |enc| {
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo {
                    texture: target,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: eye_index as u32 * width, y: 0, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d { width, height: width, depth_or_array_layers: 1 },
            )
        });
        self.queue.submit([enc.finish()]);
        self.gpu.note_submit();
        Ok(())
    }

    /// Face `face`'s latest pictures, a texture twice `width` across (made, empty, when the width changed).
    pub fn master(&mut self, face: usize, width: u32) -> &wgpu::Texture {
        if self.masters.first().is_none_or(|t| t.height() != width) {
            self.masters = (0..6)
                .map(|_| {
                    self.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("3d-worlds face pictures"), // i18n: not shown (a GPU debug label)
                        size: wgpu::Extent3d { width: 2 * width, height: width, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    })
                })
                .collect();
        }
        &self.masters[face]
    }

    /// Draws face `face` for the eye at `eye` into its pictures (see [`FaceRenderer::render`]), over the backdrop of `opening` where
    /// its rays go through it.
    pub fn render_master(&mut self, cube: &Cube, placement: &Placement, eye: V3, eye_index: usize, face: usize, count: usize, opening: Option<&Opening>) -> anyhow::Result<()> {
        let target = self.master(face, cube.width()).clone();
        let Some(opening) = opening else {
            return self.render(cube, placement, eye, eye_index, face, count, &target);
        };
        let width = cube.width();
        let camera = cube.camera(face, eye, placement);
        self.gpu.count = count.min(self.total).max(1.min(self.total));
        let view = self.scratch(width).clone();
        self.last_camera = Some(camera);
        self.gpu.draw(&camera, self.background, &view, self.transparent)?;
        // Into its half texel for texel, the backdrop under it: a slot of its own, as a batch's twelve are each submitted apart.
        let bytes = opening::params(&IDENTITY, [width, width, width, eye_index as u32 * width], true, Some((opening, opening::texel_rays(cube, face, eye), eye)));
        let slot = (face * 2 + eye_index) as u64 % RESAMPLE_SLOTS;
        let face_view = target.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.resample_pass(&mut enc, slot, &bytes, &view, &face_view, width);
        self.queue.submit([enc.finish()]);
        self.gpu.note_submit();
        Ok(())
    }

    /// One dispatch of the resample pass, its `Params` in uniform slot `slot`: `from` into `into`'s texels.
    fn resample_pass(&self, enc: &mut wgpu::CommandEncoder, slot: u64, bytes: &[u8; 256], from: &wgpu::TextureView, into: &wgpu::TextureView, width: u32) {
        let offset = slot * RESAMPLE_SLOT;
        self.queue.write_buffer(&self.resample.uniforms, offset, bytes);
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("3d-worlds resample"), // i18n: not shown (a GPU debug label)
            layout: &self.resample.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.resample.uniforms, offset, size: wgpu::BufferSize::new(RESAMPLE_SLOT) }),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(from) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.resample.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(into) },
            ],
        });
        let mut pass = self.gpu.profiled_pass(enc, "resample");
        pass.set_pipeline(&self.resample.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(width.div_ceil(16), width.div_ceil(16), 1);
    }

    /// The largest wide view the batches will draw (the preset's density) and the faces' width: the wide textures and the renderer's image
    /// buffers are made that large once, and smaller views drawn in them (batch 1229 budget). Changing it makes them again at the next view.
    pub fn wide_room(&mut self, wide: (u32, u32), face_width: u32) {
        if self.wide_room != wide {
            self.wide_room = wide;
            self.wide = [None, None];
        }
        self.gpu.keep_image_room(wide.0.max(face_width), wide.1.max(face_width));
    }

    /// Draws eye `eye_index`'s wide view `camera` (play space) of the first `count` splats, in the top left of its texture.
    pub fn render_wide(&mut self, eye_index: usize, camera: &PlayCamera, placement: &Placement, count: usize) -> anyhow::Result<()> {
        let (room_w, room_h) = (camera.width.max(self.wide_room.0), camera.height.max(self.wide_room.1));
        if self.wide[eye_index].as_ref().is_none_or(|(t, _)| t.width() < camera.width || t.height() < camera.height || (self.wide_room.0 == 0 && (t.width(), t.height()) != (camera.width, camera.height))) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("3d-worlds wide view"), // i18n: not shown (a GPU debug label)
                size: wgpu::Extent3d { width: room_w, height: room_h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.wide[eye_index] = Some((texture, view));
        }
        self.wide_size[eye_index] = (camera.width, camera.height);
        self.gpu.count = count.min(self.total).max(1.min(self.total));
        let view = self.wide[eye_index].as_ref().expect("made above").1.clone();
        let camera = camera.camera(placement);
        self.last_camera = Some(camera);
        self.gpu.draw(&camera, self.background, &view, self.transparent)?;
        Ok(())
    }

    /// Face `face` of a cube taking over (view::Work::Switch): drawn once from the cube's centre at half the faces' resolution and resampled into
    /// both eyes' halves of its pictures, under the wide views resampled after it.
    pub fn render_backdrop(&mut self, cube: &Cube, placement: &Placement, face: usize, count: usize, opening: Option<&Opening>) -> anyhow::Result<()> {
        let width = cube.width();
        let half = width.div_ceil(2);
        let camera = cube.half_camera(face, half);
        if self.backdrop.as_ref().is_none_or(|(t, _)| t.width() != camera.width) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("3d-worlds switch backdrop"), // i18n: not shown (a GPU debug label)
                size: wgpu::Extent3d { width: camera.width, height: camera.height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.backdrop = Some((texture, view));
        }
        self.gpu.count = count.min(self.total).max(1.min(self.total));
        let view = self.backdrop.as_ref().expect("made above").1.clone();
        let drawn = camera.camera(placement);
        self.last_camera = Some(drawn);
        self.gpu.draw(&drawn, self.background, &view, self.transparent)?;
        self.master(face, width);
        let h = cube.homography(face, &camera);
        let face_view = self.masters[face].create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        for eye in 0..2 {
            let backdrop = opening.map(|o| (o, opening::texel_rays(cube, face, camera.eye), camera.eye));
            let bytes = opening::params(&h, [width, camera.width, camera.height, eye as u32 * width], false, backdrop);
            self.resample_pass(&mut enc, (face * 2 + eye) as u64 % RESAMPLE_SLOTS, &bytes, &view, &face_view, width);
        }
        self.queue.submit([enc.finish()]);
        self.gpu.note_submit();
        Ok(())
    }

    /// Resamples the eyes' wide views (drawn by [`FaceRenderer::render_wide`]) into the faces' pictures: `jobs` lists
    /// (face, eye, its wide camera), over the backdrop of `opening` where their rays go through it; then each face listed in
    /// `publish` is copied to its target.
    pub fn resample(&mut self, cube: &Cube, jobs: &[(usize, usize, PlayCamera)], publish: &[(usize, &wgpu::Texture)], opening: Option<&Opening>) {
        let width = cube.width();
        self.master(0, width);
        let mut enc = self.device.create_command_encoder(&Default::default());
        for (slot, &(face, eye, camera)) in jobs.iter().take(RESAMPLE_SLOTS as usize).enumerate() {
            let Some((_, wide_view)) = self.wide[eye].as_ref() else { continue };
            let h = cube.homography(face, &camera);
            let backdrop = opening.map(|o| (o, opening::texel_rays(cube, face, camera.eye), camera.eye));
            let mut bytes = opening::params(&h, [width, camera.width, camera.height, eye as u32 * width], false, backdrop);
            // h0.w: the edges' lift of a view drawn below the preset's density.
            bytes[12..16].copy_from_slice(&self.sharpen.max(0.0).to_le_bytes());
            let face_view = self.masters[face].create_view(&Default::default());
            self.resample_pass(&mut enc, slot as u64, &bytes, wide_view, &face_view, width);
        }
        let masters = &self.masters;
        self.gpu.timed_copies(&mut enc, "copy", |enc| {
            for &(face, target) in publish {
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture: &masters[face], mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: 2 * width, height: width, depth_or_array_layers: 1 },
                );
            }
        });
        self.queue.submit([enc.finish()]);
        self.gpu.note_submit();
    }

    /// Eye `eye_index`'s last wide view (a bench's pictures, batch 1229 kernels), and the part of it that view drew (its top left).
    pub fn wide_picture(&self, eye_index: usize) -> Option<(&wgpu::Texture, (u32, u32))> {
        self.wide.get(eye_index)?.as_ref().map(|(t, _)| (t, self.wide_size[eye_index]))
    }

    /// Times every batch pass by pass from now on, when the device was made for it ([`device_with`]): whether it is. Never called, nothing of it
    /// exists (batch 1229 M).
    pub fn time_batches(&mut self) -> bool {
        self.gpu.profile_batches()
    }

    /// What the batches since the last reading cost the GPU, pass by pass ([`FaceRenderer::time_batches`]); waits for them.
    pub fn take_times(&self) -> Option<orbiters_reconstruct::gpu::PassTimes> {
        self.gpu.take_profile()
    }

    /// The splats the last view drew and the tile entries they made, and the splats it was given (a bench's: reads them back).
    pub fn last_view_counts(&self) -> anyhow::Result<(usize, u64, usize)> {
        let (drawn, entries) = self.gpu.last_view_counts()?;
        Ok((drawn, entries, self.gpu.count))
    }

    /// The last view's tiles with entries, and the most and the 99th percentile of entries one walked ([`Gpu::last_view_tiles`]: a bench's).
    pub fn last_view_tiles(&self) -> anyhow::Result<(usize, u32, u32)> {
        self.gpu.last_view_tiles()
    }

    /// Waits until the GPU finished what was asked. Returns whether a picture drawn since left splats out (the
    /// renderer's sort was short for it): those faces are drawn again.
    pub fn finish(&mut self) -> anyhow::Result<bool> {
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| orbiters_core::app_log::fault(poll_kind(&e), None, tr!("waiting for the GPU: {error}", error = e)))?; // i18n: not shown (the log)
        let redraw = self.gpu.needs_redraw();
        // A later eye can consume and clear the renderer's redraw flag for an earlier eye. The monotonic counter
        // still remembers that the stereo batch lost entries, so the complete batch is refreshed.
        let overflowed = self.gpu.overflows != self.overflows_seen;
        self.overflows_seen = self.gpu.overflows;
        Ok(redraw || overflowed)
    }

    /// Views up to `width` x `height` are drawn in buffers made once ([`Gpu::keep_image_room`]): a view on a screen changes its size as it costs.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn keep_room(&mut self, width: u32, height: u32) {
        self.gpu.keep_image_room(width, height);
    }

    /// Draws `camera`'s view into the top left of `target` (an RGBA8 storage texture at least its size) and waits for it. Says whether it is to be
    /// drawn again ([`FaceRenderer::finish`]): it showed far more than the one before it, and some of that was left out.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn draw_into(&mut self, camera: &orbiters_reconstruct::camera::Camera, count: usize, target: &wgpu::TextureView) -> anyhow::Result<bool> {
        self.gpu.count = count.min(self.total).max(1.min(self.total));
        self.last_camera = Some(*camera);
        self.gpu.draw(camera, self.background, target, self.transparent)?;
        self.finish()
    }

    /// Draws the eye's own view (as a headset would show it), into an RGBA8 picture: the reference the cube's
    /// pictures are compared with offline.
    pub fn render_view(&mut self, camera: &orbiters_reconstruct::camera::Camera, count: usize) -> anyhow::Result<Vec<u8>> {
        self.gpu.count = count.min(self.total).max(1.min(self.total));
        // A picture asked once is drawn whole: the renderer's sort is sized by the picture before, and one that shows far more (all of a capture after a
        // near part of it) had its farther splats left out, with nothing to draw it again as [`FaceRenderer::finish`] has the headset's faces drawn again
        // (round 20: a capture in a hand came out as the middle of itself).
        self.gpu.render(camera, self.background)?;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("3d-worlds reference view"), // i18n: not shown (a GPU debug label)
            size: wgpu::Extent3d { width: camera.width, height: camera.height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Self::present_on(&self.gpu, self.transparent, &texture.create_view(&Default::default()));
        read_texture(&self.device, &self.queue, &texture)
    }
}

/// A face texture: twice `width` across (left eye, right eye), `width` high, RGBA8 holding encoded sRGB.
pub fn face_texture(device: &wgpu::Device, width: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("3d-worlds face"), // i18n: not shown (a GPU debug label)
        size: wgpu::Extent3d { width: 2 * width, height: width, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// A texture's pixels (RGBA8, rows packed).
pub fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> anyhow::Result<Vec<u8>> {
    let (w, h) = (texture.width(), texture.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("3d-worlds readback"), // i18n: not shown (a GPU debug label)
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| orbiters_core::app_log::fault(poll_kind(&e), None, tr!("waiting for the GPU: {error}", error = e)))?; // i18n: not shown (the log)
    let data = slice.get_mapped_range().map_err(|e| orbiters_core::app_log::fault("GPU read back", None, tr!("reading back: {error}", error = format!("{e:?}"))))?; // i18n: not shown (the log)
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        out.extend_from_slice(&data[y * row as usize..y * row as usize + w as usize * 4]);
    }
    drop(data);
    buffer.unmap();
    Ok(out)
}

/// Times a closure, in milliseconds.
pub fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let out = f();
    (out, start.elapsed().as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod device_tests {
    use super::*;

    /// Batch 1222: a Mac was asked for a Vulkan adapter, and no 3D view of the overlay opened there. What this computer's system has is what is asked for, and
    /// where it has a GPU at all (the test runners of Windows and Linux may have none) it opens.
    #[test]
    fn the_3d_pictures_ask_for_what_this_system_draws_with() {
        let asked = if cfg!(windows) { wgpu::Backends::DX12 } else if cfg!(target_vendor = "apple") { wgpu::Backends::METAL } else { wgpu::Backends::VULKAN };
        assert_eq!(BACKENDS, asked);
        #[cfg(target_vendor = "apple")]
        {
            let (adapter, _device, _queue) = device(None).expect("every Mac has Metal");
            assert_eq!(adapter.get_info().backend, wgpu::Backend::Metal);
        }
    }
}

#[cfg(test)]
mod small_tests {
    use super::super::stereo::{self, Small};
    use super::*;

    /// Draws a real session small: `ORBIT_SESSION=<its folder> ORBIT_OUT=<a .png>`. What surrounds it must be transparent,
    /// which only a headset could otherwise tell.
    #[test]
    #[ignore = "needs a GPU and a real session"]
    fn a_capture_small_stands_in_nothing() {
        let dir = std::path::PathBuf::from(std::env::var("ORBIT_SESSION").unwrap());
        let out = std::path::PathBuf::from(std::env::var("ORBIT_OUT").unwrap());
        let full = super::super::catalog::read_local(&dir, &Default::default()).unwrap();
        let capture = full.around_subject();
        // A head at the room's middle, looking down -Z.
        let head = orbiters_openvr::Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
        let small = Small::new(&capture.view, &head, capture.small_reach());
        let placement = small.placement(capture.view.eye());
        println!("{} splats, showing {} within {} m at size {}", capture.gaussians.len(), capture.within(small.reach()), small.reach(), small.size());
        let (_adapter, device, queue) = super::device(None).unwrap();
        let mut renderer = FaceRenderer::new(device, queue);
        renderer.load(&capture).unwrap();
        renderer.make_transparent().unwrap();
        let (w, h) = (1024, 1024);
        let camera = stereo::eye_camera(&head, [-1.0, 1.0, -1.0, 1.0], w, h, &placement);
        let t = std::time::Instant::now();
        let pixels = renderer.render_view(&camera, capture.within(small.reach())).unwrap();
        println!("drawn in {:?}", t.elapsed());
        let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
        for (x, y) in [(2, 2), (w - 3, 2), (2, h - 3), (w - 3, h - 3)] {
            assert_eq!(alpha(x, y), 0, "nothing in the corner {x},{y}");
        }
        let covered = pixels.chunks_exact(4).filter(|p| p[3] > 200).count();
        let clear = pixels.chunks_exact(4).filter(|p| p[3] == 0).count();
        println!("{:.1}% solid, {:.1}% clear", covered as f32 * 100.0 / (w * h) as f32, clear as f32 * 100.0 / (w * h) as f32);
        assert!(covered > 1000, "it shows");
        assert!(pixels.chunks_exact(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "premultiplied");
        // Over a checkerboard, as the room behind it.
        let mut shown = pixels.clone();
        for (i, p) in shown.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let back: u32 = if (x / 32 + y / 32) % 2 == 0 { 70 } else { 110 };
            for c in 0..3 {
                p[c] = (p[c] as u32 + back * (255 - p[3] as u32) / 255).min(255) as u8;
            }
            p[3] = 255;
        }
        super::super::shots::write_png(&out, w, h, &shown).unwrap();
    }

    /// I-view-forward's cost (Enzo, 2026-11-13): a real capture in a panel's hole, both eyes' wide views as a batch draws them at Balanced, timed
    /// with the cut it had (its round under a ceiling, the first splats by distance) and with the one it has (all behind its near edge, to the far
    /// end). `ORBIT_SESSION=<its folder>`; `ORBIT_ROUNDS` batches each (default 60). Prints each one's median and 95th percentile.
    #[test]
    #[ignore = "needs a GPU and a real session"]
    fn a_capture_in_a_hole_costs() {
        use super::super::view::{Quality, WIDE_MARGIN};
        let dir = std::path::PathBuf::from(std::env::var("ORBIT_SESSION").unwrap());
        let rounds: usize = std::env::var("ORBIT_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
        let full = super::super::catalog::read_local(&dir, &Default::default()).unwrap();
        let capture = std::sync::Arc::new(full.around_subject());
        let head = orbiters_openvr::Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
        // The side panel's hole about where a hand holds it: 0.45 m ahead, a little low, facing the eyes.
        let at = orbiters_openvr::Matrix34 { m: [[1.0, 0.0, 0.0, 0.08], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.45]] };
        let frame = capture.hole_frame();
        let dock = stereo::SmallDock::behind(&capture.view, &at, 0.07, frame.1);
        let small = Small::new(&capture.view, &head, capture.small_reach()).at_dock(&dock).framed(frame);
        let placement = small.placement(capture.view.eye());
        let (_adapter, device, queue) = super::device(None).unwrap();
        let mut renderer = FaceRenderer::new(device, queue);
        renderer.load(&capture).unwrap();
        renderer.make_transparent().unwrap();
        // The cut it had: across the ground within its reach, its last fifth fading, nothing over its ceiling (its last part fading).
        let (middle, reach) = (small.middle(capture.view.eye()), small.reach());
        let ceiling = capture.view.ground() + reach * 1.02;
        let before: Vec<u8> = capture
            .gaussians
            .means
            .iter()
            .map(|m| {
                let far = (m[0] - middle[0]).hypot(m[2] - middle[2]);
                if far > reach || m[1] > ceiling {
                    return 2;
                }
                let by_edge = ((far - reach * 0.8) / (reach * 0.2)).max(0.0);
                let by_top = ((m[1] - (ceiling - reach * 0.14)) / (reach * 0.14)).max(0.0);
                let t = by_edge.max(by_top).clamp(0.0, 1.0);
                if t <= 0.0 { 0 } else { 128 + (t * 127.0) as u8 }
            })
            .collect();
        let cut = stereo::Cut::of(&small, &capture.view);
        let after = marks_of(&cut, &capture.gaussians.means);
        let eyes = [[-0.032, 1.6, 0.0], [0.032, 1.6, 0.0]];
        let tangents = [[-1.33, 1.0, -1.15, 1.08], [-1.0, 1.33, -1.15, 1.08]];
        let quality = Quality::Balanced;
        let cameras = [0, 1].map(|e| {
            let mut view = head;
            view.m[0][3] = eyes[e][0];
            PlayCamera::wide(&view, tangents[e], WIDE_MARGIN, quality.wide_per_tan(), 3072)
        });
        println!("{} splats; reach {reach}; wide views {}x{}", capture.gaussians.len(), cameras[0].width, cameras[0].height);
        for (name, marks, count) in [("before", &before, capture.within(reach + small.moved_by())), ("after", &after, capture.gaussians.len())] {
            renderer.gpu.count = renderer.total;
            renderer.gpu.set_marks(marks);
            let drawn = marks[..count].iter().filter(|m| **m != 2).count();
            let mut times = Vec::new();
            for round in 0..rounds + 5 {
                let t = std::time::Instant::now();
                for e in 0..2 {
                    renderer.render_wide(e, &cameras[e], &placement, count).unwrap();
                }
                renderer.finish().unwrap();
                if round >= 5 {
                    times.push(t.elapsed().as_secs_f64() * 1000.0);
                }
            }
            times.sort_by(f64::total_cmp);
            println!("{name}: {drawn} of {count} splats drawn; a batch (two eyes) median {:.2} ms, p95 {:.2} ms", times[times.len() / 2], times[times.len() * 95 / 100]);
        }
    }

    /// G1's layer as the GPU really draws it: a face's picture drawn texel for texel, then resampled from a wide view, each over an
    /// opening seen through part of the face, read back and compared texel by texel with what `opening::texel` reasons (the tests of
    /// opening.rs prove that covers the whole hole and keeps the capture in front). Runs on this computer's GPU, a moment's work.
    #[test]
    fn the_gpu_draws_the_backdrop_under_the_capture_as_reasoned() {
        use super::super::opening::{self, Look, Opening};
        let Ok((_adapter, device, queue)) = super::device(None) else {
            eprintln!("no GPU adapter here: the shader's backdrop is not compared"); // i18n: not shown (a test's note)
            return;
        };
        let mut renderer = FaceRenderer::new(device.clone(), queue.clone());
        let cube = stereo::Cube { center: [0.0, 1.6, 0.0], half: 1.5, pixels: 56, margin: 4 };
        let width = cube.width();
        let eye = [0.03, 1.6, 0.0];
        // A hole 0.5 m ahead, a little low, facing the eye: seen through the middle of the face ahead (face 0, -Z).
        let place = orbiters_openvr::Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.55], [0.0, 0.0, 1.0, -0.5]] };
        let o = Opening::in_sheet(place, [0.15, 0.08], [-0.3, -0.2, 0.3, 0.2], 0.2, Look::ours([0x00, 0xda, 0x6d], false));
        // The capture's picture: an opaque splat on the left half, a half-covering one across the middle, nothing elsewhere (premultiplied).
        let picture: Vec<[u8; 4]> = (0..width * width)
            .map(|i| {
                let (x, y) = (i % width, i / width);
                if x < 32 {
                    [200, 90, 30, 255]
                } else if (28..36).contains(&y) {
                    [60, 20, 70, 128]
                } else {
                    [0; 4]
                }
            })
            .collect();
        let from = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test picture"), // i18n: not shown (a GPU debug label)
            size: wgpu::Extent3d { width, height: width, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bytes: Vec<u8> = picture.iter().flatten().copied().collect();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &from, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(width) },
            wgpu::Extent3d { width, height: width, depth_or_array_layers: 1 },
        );
        let master = renderer.master(0, width).clone();
        let mut enc = device.create_command_encoder(&Default::default());
        let params = opening::params(&IDENTITY, [width, width, width, 0], true, Some((&o, opening::texel_rays(&cube, 0, eye), eye)));
        renderer.resample_pass(&mut enc, 0, &params, &from.create_view(&Default::default()), &master.create_view(&Default::default()), width);
        queue.submit([enc.finish()]);
        let got = read_texture(&device, &queue, &master).unwrap();
        let rays = opening::texel_rays(&cube, 0, eye);
        let ray = |x: u32, y: u32| stereo::add(stereo::add(stereo::scale(rays[0], x as f32), stereo::scale(rays[1], y as f32)), rays[2]);
        let to_f = |p: [u8; 4]| p.map(|v| v as f32 / 255.0);
        let (mut covered, mut capture_kept, mut cut) = (0, 0, 0);
        for y in 0..width {
            for x in 0..width {
                let c = picture[(y * width + x) as usize];
                let want = opening::texel(to_f(c), Some(&o), eye, ray(x, y), [x, y]).map(|v| (v * 255.0).round().clamp(0.0, 255.0) as i32);
                let at = ((y * 2 * width + x) * 4) as usize;
                let have = [0, 1, 2, 3].map(|k| got[at + k] as i32);
                assert!((0..4).all(|k| (want[k] - have[k]).abs() <= 2), "texel {x},{y}: the GPU drew {have:?}, reasoned {want:?}");
                let through = o.hit(eye, ray(x, y)).is_some();
                covered += through as u32;
                capture_kept += (through && c[3] == 255 && have == [200, 90, 30, 255]) as u32;
                cut += (!through && c[3] > 0 && have == [0; 4]) as u32;
            }
        }
        assert!(covered > 100 && covered < width * width / 2, "the hole is seen through part of the face: {covered} texels");
        assert!(capture_kept >= 50, "the opaque splats seen through the hole are untouched: {capture_kept}");
        assert!(cut >= 20 * width, "the capture is not drawn where its rays miss the hole: {cut}");
        // Through a wide view: a wide picture with nothing in it, resampled into the face over the backdrop. Texels it covers are the backdrop
        // where the hole is seen and empty elsewhere; texels it does not cover keep what the whole face had.
        let view = orbiters_openvr::Matrix34 { m: [[1.0, 0.0, 0.0, eye[0]], [0.0, 1.0, 0.0, eye[1]], [0.0, 0.0, 1.0, eye[2]]] };
        let wide = stereo::PlayCamera::wide(&view, [-0.4, 0.4, -0.4, 0.4], 0.0, 60.0, 256);
        let empty = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test wide view"), // i18n: not shown (a GPU debug label)
            size: wgpu::Extent3d { width: wide.width, height: wide.height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &empty, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &vec![0u8; (wide.width * wide.height * 4) as usize],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(wide.width * 4), rows_per_image: Some(wide.height) },
            wgpu::Extent3d { width: wide.width, height: wide.height, depth_or_array_layers: 1 },
        );
        let empty_view = empty.create_view(&Default::default());
        renderer.wide[0] = Some((empty, empty_view));
        renderer.resample(&cube, &[(0, 0, wide)], &[], Some(&o));
        let after = read_texture(&device, &queue, &master).unwrap();
        let h = cube.homography(0, &wide);
        let (mut inside, mut kept) = (0, 0);
        for y in 0..width {
            for x in 0..width {
                let t = [x as f32, y as f32, 1.0];
                let p = [stereo::dot(h[0], t), stereo::dot(h[1], t), stereo::dot(h[2], t)];
                let (wx, wy) = (p[0] / p[2], p[1] / p[2]);
                let at = ((y * 2 * width + x) * 4) as usize;
                let have = [0, 1, 2, 3].map(|k| after[at + k] as i32);
                if p[2] > 1e-6 && wx >= 0.6 && wy >= 0.6 && wx <= wide.width as f32 - 1.6 && wy <= wide.height as f32 - 1.6 {
                    inside += 1;
                    let want = opening::texel([0.0; 4], Some(&o), eye, ray(x, y), [x, y]).map(|v| (v * 255.0).round() as i32);
                    assert!((0..4).all(|k| (want[k] - have[k]).abs() <= 2), "wide, texel {x},{y}: the GPU drew {have:?}, reasoned {want:?}");
                } else if p[2] <= 1e-6 || wx < 0.4 || wy < 0.4 || wx > wide.width as f32 - 1.4 || wy > wide.height as f32 - 1.4 {
                    kept += 1;
                    assert_eq!(have, [0, 1, 2, 3].map(|k| got[at + k] as i32), "wide, texel {x},{y} it does not cover kept");
                }
            }
        }
        assert!(inside > 200 && kept > 200, "{inside} texels resampled, {kept} kept");
    }

    /// A cube switch as view::Work::Switch draws it (batch 1229, stereo + cull): where each eye's wide view covers a face, what the eye sees is
    /// what a wide batch from the same place shows after the twelve faces drawn whole (within 1 of 255: the same resampling over another
    /// backdrop), and against the faces drawn whole the usual difference of a wide view resampled (30 dB at least); everywhere else the
    /// half-resolution backdrop fills every texel, so nothing the faces held before shows through.
    #[test]
    fn a_switch_shows_the_eyes_what_the_whole_cube_does() {
        use super::super::catalog::Capture;
        use super::super::stereo::{Placement, StartView};
        use super::super::view::{self, Job, Work, HALF_M, MARGIN, WIDE_MARGIN};
        let Ok((_adapter, device, queue)) = super::device(None) else {
            eprintln!("no GPU adapter here: the switch is not compared"); // i18n: not shown (a test's note)
            return;
        };
        let mut state = 1229u64;
        let mut rng = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut g = orbiters_reconstruct::gaussians::Gaussians::default();
        for _ in 0..30_000 {
            // A room around the eye: walls 2 to 6 m away, a floor and a ceiling.
            let a = rng() * std::f32::consts::TAU;
            let r = 2.0 + 4.0 * rng();
            let p = [r * a.cos(), rng() * 3.2, r * a.sin()];
            let q = [0.5 + rng(), rng() - 0.5, rng() - 0.5, rng() - 0.5];
            g.push(p, [-3.0 + rng(); 3], q, 2.0, [rng(), rng(), rng()]);
        }
        let capture = Capture::new(g, None, StartView { position: [0.0, 1.6, 0.0], target: [0.0, 1.6, 1.0], floor: Some(0.0), eye_height: None });
        let mut renderer = FaceRenderer::new(device.clone(), queue.clone());
        renderer.load(&capture).unwrap();
        let head = looking([0.0, 1.6, 0.0], [0.3, 1.5, -1.0]);
        let placement = Placement::at(&capture.view, &head);
        let views = super::super::shots::eye_views(&head);
        let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
        let cube = stereo::Cube { center: stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5), half: HALF_M, pixels: 192, margin: MARGIN };
        let width = cube.width();
        let tangents = [super::super::shots::LEFT_TANGENTS, super::super::shots::right_tangents()];
        let cameras = stereo::PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, 96.0, 1024);
        let targets: Vec<wgpu::Texture> = (0..12).map(|_| face_texture(&device, width)).collect();
        let refs: Vec<&wgpu::Texture> = targets.iter().collect();
        let all: Vec<(usize, usize)> = (0..6).map(|f| (f, 0)).collect();
        let count = capture.gaussians.len();
        let job = |work| Job { id: 1, cube, cube_index: 1, placement, eyes, work, count, clip: None, opening: None };
        let read = |renderer: &FaceRenderer| (0..6).map(|f| read_texture(&renderer.device, &renderer.queue, &targets[f * 2]).unwrap()).collect::<Vec<_>>();
        view::draw(&mut renderer, &job(Work::Faces(all.clone())), &refs).unwrap();
        let whole = read(&renderer);
        view::draw(&mut renderer, &job(Work::Wide { cameras, faces: all.clone() }), &refs).unwrap();
        let wide = read(&renderer);
        // What the faces held before: magenta, which no texel may keep.
        let magenta: Vec<u8> = [255u8, 0, 255, 255].repeat((2 * width * width) as usize);
        for f in 0..6 {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: renderer.master(f, width), mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &magenta,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(2 * width * 4), rows_per_image: Some(width) },
                wgpu::Extent3d { width: 2 * width, height: width, depth_or_array_layers: 1 },
            );
        }
        view::draw(&mut renderer, &job(Work::Switch { cameras, faces: all.clone() }), &refs).unwrap();
        let soft = read(&renderer);
        let (mut covered, mut far_off, mut sum, mut unlike) = (0u64, 0u64, 0f64, 0u64);
        for f in 0..6 {
            assert!(soft[f].chunks_exact(4).all(|p| p != [255, 0, 255, 255]), "face {f}: a texel kept what the faces held before");
            for (e, camera) in cameras.iter().enumerate() {
                let h = cube.homography(f, camera);
                for y in 0..width {
                    for x in 0..width {
                        let t = [x as f32, y as f32, 1.0];
                        let p = [stereo::dot(h[0], t), stereo::dot(h[1], t), stereo::dot(h[2], t)];
                        let (wx, wy) = (p[0] / p[2], p[1] / p[2]);
                        if p[2] <= 1e-6 || wx < 1.0 || wy < 1.0 || wx > camera.width as f32 - 2.0 || wy > camera.height as f32 - 2.0 {
                            continue;
                        }
                        let at = ((y * 2 * width + e as u32 * width + x) * 4) as usize;
                        covered += 1;
                        let d = (0..3).map(|k| (whole[f][at + k] as i32 - soft[f][at + k] as i32).abs()).max().unwrap();
                        far_off += u64::from(d > 24);
                        unlike += u64::from((0..3).any(|k| (wide[f][at + k] as i32 - soft[f][at + k] as i32).abs() > 1));
                        sum += (0..3).map(|k| ((whole[f][at + k] as f64 - soft[f][at + k] as f64) / 255.0).powi(2)).sum::<f64>() / 3.0;
                    }
                }
            }
        }
        let psnr = -10.0 * (sum / covered.max(1) as f64).log10();
        eprintln!("{covered} texels the wide views cover: {unlike} unlike the wide batch's; against the faces drawn whole {psnr:.1} dB, {far_off} off by more than 24");
        assert!(covered > 50_000, "{covered}");
        assert_eq!(unlike, 0, "texels the wide views cover differ from a wide batch's");
        assert!(psnr >= 30.0, "{psnr:.1} dB against the faces drawn whole");
    }

    /// A camera at `eye` looking at `at` (play space), up kept up.
    fn looking(eye: stereo::V3, at: stereo::V3) -> orbiters_openvr::Matrix34 {
        let back = stereo::sub(eye, at);
        let back = stereo::scale(back, 1.0 / stereo::length(back));
        let right = stereo::cross([0.0, 1.0, 0.0], back);
        let right = stereo::scale(right, 1.0 / stereo::length(right));
        let up = stereo::cross(back, right);
        orbiters_openvr::Matrix34 { m: [[right[0], up[0], back[0], eye[0]], [right[1], up[1], back[1], eye[1]], [right[2], up[2], back[2], eye[2]]] }
    }

    /// Floaters' evidence: `ORBIT_SESSION` drawn small before and after its floaters go, and only what went, from the same
    /// cameras, into `ORBIT_OUT_DIR` as `<ORBIT_NAME>-<camera>-{before,after,removed}.png`, with what it took and how much of the
    /// picture the removed splats made. `FLOATER_RULE` ("faint,large,round,blob,solid,around,empty") tries another rule, `ORBIT_MASK`
    /// (a byte a splat) another choice; `ORBIT_MASK_OUT` writes the rule's; `ORBIT_DUMP` writes the capture and its small view.
    #[test]
    #[ignore = "needs a GPU and a real session"]
    fn floaters_before_and_after() {
        use super::super::floaters;
        let dir = std::path::PathBuf::from(std::env::var("ORBIT_SESSION").unwrap());
        let out = std::path::PathBuf::from(std::env::var("ORBIT_OUT_DIR").unwrap());
        let name = std::env::var("ORBIT_NAME").unwrap_or_else(|_| "capture".into());
        std::fs::create_dir_all(&out).unwrap();
        let full = super::super::catalog::read_local(&dir, &Default::default()).unwrap();
        let rule = match std::env::var("FLOATER_RULE") {
            Ok(r) => {
                let v: Vec<f32> = r.split(',').map(|x| x.trim().parse().unwrap()).collect();
                floaters::Rule { faint: v[0], large: v[1], round: v[2], blob: v[3], solid: v[4], around: v[5], empty: v[6] }
            }
            Err(_) => floaters::Rule::default(),
        };
        // Timed as it runs when a capture opens, a few times.
        let mut floating = Vec::new();
        let mut times = Vec::new();
        for _ in 0..5 {
            let t = std::time::Instant::now();
            floating = floaters::floating_by(&full.gaussians, &rule);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        if let Ok(out) = std::env::var("ORBIT_MASK_OUT") {
            std::fs::write(out, floating.iter().map(|f| *f as u8).collect::<Vec<u8>>()).unwrap();
        }
        if let Ok(mask) = std::env::var("ORBIT_MASK") {
            floating = std::fs::read(mask).unwrap().into_iter().map(|b| b != 0).collect();
        }
        times.sort_by(f64::total_cmp);
        let removed = floating.iter().filter(|f| **f).count();
        let n = full.gaussians.len();
        let g = &full.gaussians;
        let alpha = |i: usize| 1.0 / (1.0 + (-g.opacity_logits[i]).exp());
        let weight = |i: usize| alpha(i) * g.log_scales[i].iter().map(|s| s.exp()).product::<f32>().powf(2.0 / 3.0);
        let (mut all_w, mut gone_w) = (0.0f64, 0.0f64);
        for i in 0..n {
            all_w += weight(i) as f64;
            if floating[i] {
                gone_w += weight(i) as f64;
            }
        }
        println!(
            "{name}: {rule:?}: {n} splats in, {removed} removed ({:.2}%), {:.1} ms (median of 5, fastest {:.1}); removed share of opacity x area {:.2}%",
            removed as f64 * 100.0 / n as f64,
            times[2],
            times[0],
            gone_w * 100.0 / all_w
        );
        let before = full.small_keeping(&vec![true; n]);
        let after = full.small_keeping(&floating.iter().map(|f| !f).collect::<Vec<_>>());
        let only = full.small_keeping(&floating);
        let head = orbiters_openvr::Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
        let small = Small::new(&before.view, &head, before.small_reach());
        let placement = small.placement(before.view.eye());
        let middle = small.anchor;
        if let Ok(dump) = std::env::var("ORBIT_DUMP") {
            use std::io::Write;
            let mut f = std::io::BufWriter::new(std::fs::File::create(&dump).unwrap());
            f.write_all(&(n as u32).to_le_bytes()).unwrap();
            for i in 0..n {
                for v in g.means[i].iter().chain(&g.log_scales[i]).chain(&g.rotations[i]).chain(std::iter::once(&g.opacity_logits[i])).chain(&g.colors[i]) {
                    f.write_all(&v.to_le_bytes()).unwrap();
                }
            }
            let frame = full.small_frame();
            let eye = placement.invert(head.m.map(|r| r[3]));
            let at = placement.invert(middle);
            std::fs::write(
                format!("{dump}.json"),
                format!(
                    "{{\"middle\":{:?},\"reach\":{},\"ground\":{},\"eye\":{:?},\"at\":{:?},\"rule\":{:?}}}",
                    frame.middle,
                    frame.reach,
                    frame.ground,
                    eye,
                    at,
                    format!("{rule:?}")
                ),
            )
            .unwrap();
        }
        let (_adapter, device, queue) = super::device(None).unwrap();
        let mut renderer = FaceRenderer::new(device, queue);
        let (w, h) = (1024u32, 1024u32);
        let tan = 0.62;
        // As held before the eyes, then from higher and from a side, closer.
        let cameras = [
            ("front", looking(head.m.map(|r| r[3]), middle)),
            ("above", looking(stereo::add(middle, [0.0, 0.42, 0.42]), middle)),
            ("side", looking(stereo::add(middle, [0.45, 0.25, 0.3]), middle)),
        ];
        // Each camera's picture before, to compare the others with.
        let mut first: Vec<Vec<u8>> = Vec::new();
        let shown_removed = only.within(small.reach());
        println!("{name}: within the small view {} splats, {} of them removed", before.within(small.reach()), shown_removed);
        for (which, capture) in [("before", &before), ("after", &after), ("removed", &only)] {
            renderer.load(capture).unwrap();
            renderer.make_transparent().unwrap();
            let count = capture.within(small.reach());
            for (c, (camera_name, view)) in cameras.iter().enumerate() {
                let camera = stereo::eye_camera(view, [-tan, tan, -tan, tan], w, h, &placement);
                let pixels = renderer.render_view(&camera, count).unwrap();
                if which == "before" {
                    first.push(pixels.clone());
                } else {
                    // Removed: how opaque what went is against what was there. After: how many pixels changed visibly.
                    let solid = |p: &[u8]| p.chunks_exact(4).map(|q| q[3] as f64).sum::<f64>();
                    let changed =
                        pixels.chunks_exact(4).zip(first[c].chunks_exact(4)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 24)).count();
                    let seen = first[c].chunks_exact(4).filter(|p| p[3] > 8).count().max(1);
                    match which {
                        "removed" => println!(
                            "{name} {camera_name}: what went is {:.1}% of the opacity drawn before",
                            solid(&pixels) * 100.0 / solid(&first[c]).max(1.0)
                        ),
                        _ => println!("{name} {camera_name}: {:.1}% of the capture's pixels changed by more than 24/255", changed as f64 * 100.0 / seen as f64),
                    }
                }
                let mut shown = pixels.clone();
                for (i, p) in shown.chunks_exact_mut(4).enumerate() {
                    let (x, y) = (i as u32 % w, i as u32 / w);
                    let back: u32 = if (x / 32 + y / 32) % 2 == 0 { 70 } else { 110 };
                    for c in 0..3 {
                        p[c] = (p[c] as u32 + back * (255 - p[3] as u32) / 255).min(255) as u8;
                    }
                    p[3] = 255;
                }
                super::super::shots::write_png(&out.join(format!("{name}-{camera_name}-{which}.png")), w, h, &shown).unwrap();
            }
        }
    }
}

/// What a wait for the GPU that failed says to the log (its kind; the words are wgpu's).
fn poll_kind(e: &wgpu::PollError) -> &'static str {
    match e {
        wgpu::PollError::Timeout => "GPU wait timed out", // i18n: not shown (the log)
        wgpu::PollError::WrongSubmissionIndex(..) => "GPU wait: wrong submission", // i18n: not shown (the log)
    }
}
