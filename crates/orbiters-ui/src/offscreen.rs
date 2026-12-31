//! Renders egui frames without a window: the screenshots for visual review and the end-to-end runs. Uses the same
//! egui-wgpu renderer, glow and blur pipelines as the desktop window (the VR overlay paints on the CPU instead).

use anyhow::Context as _;
use egui::{ColorImage, RawInput};
use egui_wgpu::wgpu;

/// A GPU request's answer, waited for (the bench, which makes its own device).
pub fn block_on<F: std::future::Future>(f: F) -> F::Output {
    pollster::block_on(f)
}

/// How what this source draws is made for a graphics card: on Windows its shaders are compiled by FXC, which every Windows has and every one of
/// them was tried with. Left to itself wgpu takes whatever `dxcompiler.dll` another program put where Windows looks for one: an old one
/// refused the character's shader, and nothing of the avatar was seen (production 60075). `WGPU_DX12_COMPILER` asks for another.
pub fn backend_options() -> wgpu::BackendOptions {
    let mut options = wgpu::BackendOptions::from_env_or_default();
    options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc.with_env();
    options
}

pub struct Offscreen {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: crate::blur::Textures,
    format: wgpu::TextureFormat,
}

impl Offscreen {
    pub fn new() -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            // `WGPU_BACKEND` as the window reads it: a test or a screenshot run on the backend the window draws with (DX12
            // on Windows) rather than the first one found.
            backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY),
            flags: wgpu::InstanceFlags::default(),
            backend_options: backend_options(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .context("no GPU adapter")?; // i18n: not shown (only the screenshot tools, run by developers, draw off screen; their failure goes to a console)
        Self::on(adapter)
    }

    /// Every GPU of this computer (its integrated GPU and its graphics card) on the backend the window draws with (DX12 on Windows, Metal on a Mac, else Vulkan), with
    /// its shaders compiled as a release build compiles them (no debug flags: the driver's compiler optimizes, and may refuse
    /// what it took unoptimized): what the person's window gets, for the tests.
    pub fn every_window_gpu() -> Vec<wgpu::Adapter> {
        // `WGPU_BACKEND` may ask for another (Vulkan on Windows, as a check of the shaders there).
        let backends = if let Some(asked) = wgpu::Backends::from_env() {
            asked
        } else if cfg!(windows) {
            wgpu::Backends::DX12
        } else if cfg!(target_os = "macos") {
            wgpu::Backends::METAL
        } else {
            wgpu::Backends::VULKAN
        };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            // Without `DEBUG` alone (it compiles shaders unoptimized, which a release build does not), keeping the validation
            // layer the other tests of this process turn on: D3D12 removes a device made before its debug layer was enabled.
            flags: wgpu::InstanceFlags::default().with_env().difference(wgpu::InstanceFlags::DEBUG),
            backend_options: backend_options(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        // The two kinds the window chooses between (`settings::WindowGpu`): not a virtual display's adapter (Virtual Desktop's
        // monitor driver is listed too, and makes no device), nor a software one.
        let kinds = [wgpu::DeviceType::IntegratedGpu, wgpu::DeviceType::DiscreteGpu];
        pollster::block_on(instance.enumerate_adapters(backends)).into_iter().filter(|a| kinds.contains(&a.get_info().device_type)).collect()
    }

    /// A renderer for one picture of a process that paints on the CPU (SteamVR's dashboard tab, `overlay::tab`): on the
    /// backend the window draws with and the GPU a game plays on (the high-performance one, whose driver that process has
    /// loaded already for its own textures), made for the picture and dropped after it.
    pub fn for_one_picture() -> anyhow::Result<Self> {
        let backends = if cfg!(windows) {
            wgpu::Backends::DX12
        } else if cfg!(target_os = "macos") {
            wgpu::Backends::METAL
        } else {
            wgpu::Backends::VULKAN
        };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::default().with_env(),
            backend_options: backend_options(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .context("no GPU adapter")?; // i18n: not shown (a log's line)
        Self::on(adapter)
    }

    /// An offscreen renderer on `adapter`.
    pub fn on(adapter: wgpu::Adapter) -> anyhow::Result<Self> {
        Self::with(adapter, wgpu::Features::empty())
    }

    /// One whose device has the GPU's clock, as the window's has: the glass is timed.
    #[cfg(test)]
    pub(crate) fn timed(adapter: wgpu::Adapter) -> anyhow::Result<Self> {
        let clock = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        Self::with(adapter, clock)
    }

    fn with(adapter: wgpu::Adapter, required_features: wgpu::Features) -> anyhow::Result<Self> {
        // Small allocator blocks and a small D3D12 view heap: the defaults reserve hundreds of MB up front.
        let limits = wgpu::Limits { max_texture_dimension_2d: 8192, max_non_sampler_bindings: 16_384, ..wgpu::Limits::default() };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("orbiters offscreen"), // i18n: not shown (names a graphics debugger shows)
            required_features,
            required_limits: limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .context("no GPU device")?; // i18n: not shown (only the screenshot tools, run by developers, draw off screen; their failure goes to a console)
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions { msaa_samples: 1, dithering: true, ..Default::default() });
        crate::install_wgpu(&device, format, 1, &mut renderer.callback_resources);
        crate::background::at_once(&mut renderer.callback_resources);
        crate::glass::at_once(&mut renderer.callback_resources);
        crate::tries::at_once(&mut renderer.callback_resources);
        Ok(Self { adapter, device, queue, renderer: std::sync::Arc::new(egui::mutex::RwLock::new(renderer)), format })
    }

    /// The GPU frames render on.
    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// The device frames render on (for interfaces that draw their own GPU content).
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// The title's blur and the panels' backdrop dispatched or drawn, whatever this device would take (their tests).
    #[cfg(test)]
    pub(crate) fn blur_as(&self, dispatched: bool) {
        let resources = &mut self.renderer.write().callback_resources;
        crate::blur::install_as(&self.device, self.format, 1, resources, dispatched);
        crate::backdrop::install_as(&self.device, self.format, 1, resources, dispatched);
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// The renderer and its textures (for the progressive blur, which draws shapes a second time).
    pub fn textures(&self) -> &crate::blur::Textures {
        &self.renderer
    }

    /// Runs one frame of `ui` and applies its texture changes; when `capture`, also paints it and returns the
    /// pixels (sRGB, opaque).
    pub fn frame(&mut self, ctx: &egui::Context, input: RawInput, ui: impl FnMut(&mut egui::Ui), capture: bool) -> anyhow::Result<Option<ColorImage>> {
        let screen = input.screen_rect.unwrap_or(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 820.0)));
        crate::tries::look(ctx, &self.renderer);
        let mut full = ctx.run_ui(input, ui);
        for (id, deltas) in full.textures_delta.set.drain() {
            for delta in deltas {
                self.renderer.write().update_texture(&self.device, &self.queue, id, &delta);
            }
        }
        let image = if capture { Some(self.paint(ctx, &full, screen)) } else { None };
        for id in full.textures_delta.free.drain() {
            self.renderer.write().free_texture(&id);
        }
        image.transpose()
    }

    /// Runs one frame of `ui` and paints it without reading it back, waiting for the GPU to finish: how long the
    /// interface took to lay out (egui's pass) and to tessellate, upload and draw (until the GPU is done).
    pub fn frame_timed(&mut self, ctx: &egui::Context, input: RawInput, ui: impl FnMut(&mut egui::Ui)) -> anyhow::Result<(std::time::Duration, std::time::Duration)> {
        let screen = input.screen_rect.unwrap_or(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 820.0)));
        let start = std::time::Instant::now();
        let mut full = ctx.run_ui(input, ui);
        let laid_out = start.elapsed();
        let start = std::time::Instant::now();
        for (id, deltas) in full.textures_delta.set.drain() {
            for delta in deltas {
                self.renderer.write().update_texture(&self.device, &self.queue, id, &delta);
            }
        }
        self.render(ctx, &full, screen, false)?;
        let drawn = start.elapsed();
        for id in full.textures_delta.free.drain() {
            self.renderer.write().free_texture(&id);
        }
        Ok((laid_out, drawn))
    }

    fn paint(&mut self, ctx: &egui::Context, full: &egui::FullOutput, screen: egui::Rect) -> anyhow::Result<ColorImage> {
        self.render(ctx, full, screen, true).map(|image| image.unwrap_or_else(|| ColorImage::filled([1, 1], egui::Color32::BLACK)))
    }

    /// Draws a frame; reads it back when `readback`, else only waits for the GPU to finish it.
    fn render(&mut self, ctx: &egui::Context, full: &egui::FullOutput, screen: egui::Rect, readback: bool) -> anyhow::Result<Option<ColorImage>> {
        let ppp = full.pixels_per_point;
        crate::text_audit::record(&full.shapes);
        let jobs = ctx.tessellate(full.shapes.clone(), ppp);
        let (w, h) = ((screen.width() * ppp).round() as u32, (screen.height() * ppp).round() as u32);
        let desc = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ppp };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("orbiters offscreen target"), // i18n: not shown (names a graphics debugger shows)
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("orbiters offscreen") }); // i18n: not shown (names a graphics debugger shows)
        let mut renderer = self.renderer.write();
        let mut commands = renderer.update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &desc);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbiters offscreen"), // i18n: not shown (names a graphics debugger shows)
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(if crate::see_through::now().is_some() { wgpu::Color::TRANSPARENT } else { wgpu::Color::BLACK }), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            renderer.render(&mut pass.forget_lifetime(), &jobs, &desc);
        }
        drop(renderer);
        if !readback {
            commands.push(encoder.finish());
            self.queue.submit(commands);
            self.device.poll(wgpu::PollType::wait_indefinitely()).context("GPU frame")?; // i18n: not shown (only the screenshot tools, run by developers, draw off screen; their failure goes to a console)
            return Ok(None);
        }
        let row = (w * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("orbiters offscreen readback"), // i18n: not shown (names a graphics debugger shows)
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        commands.push(encoder.finish());
        self.queue.submit(commands);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).context("GPU readback")?; // i18n: not shown (only the screenshot tools, run by developers, draw off screen; their failure goes to a console)
        let mapped = slice.get_mapped_range().context("map readback")?; // i18n: not shown (only the screenshot tools, run by developers, draw off screen; their failure goes to a console)
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let start = y * row as usize;
            rgba.extend_from_slice(&mapped[start..start + w as usize * 4]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba)))
    }
}

/// Writes an image as PNG.
pub fn save_png(path: &std::path::Path, image: &ColorImage) -> anyhow::Result<()> {
    crate::text_audit::end_scene(&path.file_stem().unwrap_or_default().to_string_lossy());
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, image.width() as u32, image.height() as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    writer.write_image_data(&bytes)?;
    Ok(())
}
