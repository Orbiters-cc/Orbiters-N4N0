//! Orbiters' own scenes of one pass that answer the pointer (batch 1260): Shedding Moon, Lantern Hill, Ringed Giant, Koi Pond,
//! Dotted Nebula, and the street lights behind Rain on Glass. All read the same uniforms (`alive_common.wgsl`).

use super::*;
use crate::background::{Finish, Style};

pub(super) const COMMON: &str = include_str!("alive_common.wgsl");
pub(super) const HASH: &str = include_str!("hash.wgsl");
/// Its uniforms: view, hand, three colours, lean, sixteen touches.
const FLOATS: usize = 4 * (6 + super::super::touch::PLACES);

/// The shader of `scene`, when it is one of these.
pub(super) fn name(scene: Scene) -> Option<&'static str> {
    Some(match scene {
        Scene::SheddingMoon => "moon",
        Scene::LanternHill => "hill",
        Scene::RingedGiant => "giant",
        Scene::KoiPond => "koi",
        Scene::RainOnGlass => "street",
        Scene::DottedNebula => "dots",
        _ => return None,
    })
}

pub(super) struct Alive {
    name: &'static str,
    params: wgpu::Buffer,
    group: wgpu::BindGroup,
}

impl Alive {
    pub(super) fn new(device: &wgpu::Device, pipelines: &Made, name: &'static str) -> Self {
        let params = uniforms(device, FLOATS);
        let group = bind(device, pipelines.get(name), &[(0, Bound::Uniforms(&params))]);
        Self { name, params, group }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, out: &wgpu::TextureView, [w, h]: [f32; 2], backdrop: &Backdrop, time: Time, moved: f64) {
        let Finish { style, .. } = backdrop.finish;
        let [a, b, c] = backdrop.colors.map(rgba);
        // It comes up out of its ground over its first second.
        let come = if time.still { 1.0 } else { time.moved.clamp(0.0, 1.0) as f32 };
        let mut floats = [[0.0f32; 4]; FLOATS / 4];
        floats[0] = [w, h, moved as f32, come * come * (3.0 - 2.0 * come)];
        floats[1] = [time.hand.at[0], time.hand.at[1], time.hand.here, w / h.max(1.0)];
        (floats[2], floats[3], floats[4]) = (a, b, c);
        floats[5] = [time.lean[0], time.lean[1], if style == Style::Normal { 0.0 } else { 1.0 }, 0.0];
        floats[6..].copy_from_slice(&time.hand.places);
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&floats));
        pass(encoder, &[out], wgpu::Color::BLACK, pipelines.get(self.name), &self.group, ONCE);
    }
}
