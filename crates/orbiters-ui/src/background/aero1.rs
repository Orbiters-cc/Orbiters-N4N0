//! Aero Shards 1: the app's first Aero Shards (batch 1129 E, as the website drew it before react-bits' current one), kept
//! beside Aero Shards 2 ([`super::aero`]) under its first id, `aero-shards`. Its code as it was (967869bf), moved here.

use crate::background::Backdrop;
use super::{bind, blur_steps, four, luma, mixed, pass, rgb, target, uniforms, view, Bound, Made, HALO, ONCE, OUT};
use egui_wgpu::wgpu;

pub(super) struct Aero {
    view: wgpu::Buffer,
    post: wgpu::Buffer,
    scene: wgpu::TextureView,
    bloom: wgpu::TextureView,
    scratch: wgpu::TextureView,
    bloom_size: [u32; 2],
    /// How far along its path the stream is, and when that was.
    travel: f64,
    at: f64,
    shards_group: wgpu::BindGroup,
    bloom_group: wgpu::BindGroup,
    blur_x_group: wgpu::BindGroup,
    blur_y_group: wgpu::BindGroup,
    finish_group: wgpu::BindGroup,
}

/// Aero Shards: the website's medium quality (a page is wider than its small canvases' high one), balanced detail, at a
/// density of 1.5.
const SHARDS: u32 = 4800;

impl Aero {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Made, sampler: &wgpu::Sampler, css: [f32; 2], size: [u32; 2]) -> Self {
        let bloom_size = css.map(|v| ((v * 0.25).round() as u32).max(1));
        let scene = target(device, size, OUT);
        let (bloom, scratch) = (target(device, bloom_size, HALO), target(device, bloom_size, HALO));
        let (params, post) = (uniforms(device, 72), uniforms(device, 24));
        let (blur_x, blur_y) = blur_steps(device, queue, bloom_size);
        let blur = pipelines.get("aero-blur");
        Aero {
            travel: 0.0,
            at: 0.0,
            bloom_size,
            shards_group: bind(device, pipelines.get("aero1-shards"), &[(0, Bound::Uniforms(&params))]),
            bloom_group: bind(device, pipelines.get("aero1-bloom"), &[(0, Bound::Texture(&scene)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&post))]),
            blur_x_group: bind(device, blur, &[(0, Bound::Texture(&bloom)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&blur_x))]),
            blur_y_group: bind(device, blur, &[(0, Bound::Texture(&scratch)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&blur_y))]),
            finish_group: bind(
                device,
                pipelines.get("aero1-finish"),
                &[(0, Bound::Texture(&scene)), (1, Bound::Texture(&bloom)), (2, Bound::Sampler(sampler)), (3, Bound::Uniforms(&post))],
            ),
            scene: view(&scene),
            bloom: view(&bloom),
            scratch: view(&scratch),
            view: params,
            post,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, out: &wgpu::TextureView, [w, h]: [f32; 2], backdrop: &Backdrop, moved: f64) {
        const SPEED: f64 = 0.2 * 0.34;
        let aspect = w / h.max(1.0);
        let length = f64::from((2.44 * aspect).hypot(5.0f32.sqrt()));
        // The stream goes on from where it is when the window's shape, and so its path, changes.
        self.travel = (self.travel + (moved - self.at).max(0.0) * SPEED / length) % 1.0;
        self.at = moved;
        let [a, b, c] = backdrop.colors.map(rgb);
        let k = ((luma(a) - 0.58) / 0.24).clamp(0.0, 1.0);
        let surface = k * k * (3.0 - 2.0 * k);
        let light = (0.38f32 * 0.38 + 0.58 * 0.58 + 1.0).sqrt();
        let floats: [[f32; 4]; 18] = [
            [aspect, 0.0125 * 0.96 * 1.1, 1.0, (moved * SPEED) as f32],
            [1.0, 1.0, 0.36, 0.0],
            [1.0, 2.0, 1.0 + (0.2f32 * 0.34).min(1.2) * 0.1, 1.12 + (0.96 - 1.12) * surface],
            [0.0, 0.0, 0.0, 1.0],
            [self.travel as f32, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0; 4],
            [0.0, 0.0, 0.54, 0.0],
            [0.0; 4],
            [0.0; 4],
            [0.0; 4],
            [0.0; 4],
            [0.46, 0.0, 0.92, 0.54],
            [-0.38 / light, 0.58 / light, 1.0 / light, 0.0],
            [surface, 0.0, 0.0, 0.0],
            four(b),
            four(mixed(c, [1.0; 3], 0.78)),
            four(c),
        ];
        queue.write_buffer(&self.view, 0, bytemuck::cast_slice(&floats));
        let post: [[f32; 4]; 6] = [
            [w, h, 1.0 / w, 1.0 / h],
            [1.0 / self.bloom_size[0] as f32, 1.0 / self.bloom_size[1] as f32, 0.2, 0.12],
            [0.5, 0.05, 0.0075, surface],
            four(a),
            [moved as f32, 0.0, 0.0, 0.0],
            four(mixed(b, c, 0.4)),
        ];
        queue.write_buffer(&self.post, 0, bytemuck::cast_slice(&post));
        let ground = wgpu::Color { r: a[0] as f64, g: a[1] as f64, b: a[2] as f64, a: 1.0 };
        pass(encoder, &[&self.scene], ground, pipelines.get("aero1-shards"), &self.shards_group, (6, SHARDS));
        pass(encoder, &[&self.bloom], wgpu::Color::BLACK, pipelines.get("aero1-bloom"), &self.bloom_group, ONCE);
        pass(encoder, &[&self.scratch], wgpu::Color::BLACK, pipelines.get("aero-blur"), &self.blur_x_group, ONCE);
        pass(encoder, &[&self.bloom], wgpu::Color::BLACK, pipelines.get("aero-blur"), &self.blur_y_group, ONCE);
        pass(encoder, &[out], ground, pipelines.get("aero1-finish"), &self.finish_group, ONCE);
    }
}
