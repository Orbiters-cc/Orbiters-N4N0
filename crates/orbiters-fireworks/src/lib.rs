//! The New Year fireworks: a menu's tiles turn into orbs of light, are launched and burst; and fireworks without end behind the window.
//!
//! Nothing is simulated: every spark is worked out on the graphics card from its number, a seed and the time (`work.wgsl`), once for both eyes,
//! then drawn as small quads (`draw.wgsl`) in light that may be brighter than a screen, with what is large and soft at a quarter of the
//! fineness, and the light that spills round it all (`finish.wgsl`, `compose.wgsl`). A firework is a small piece of WGSL ([`Variant`]).
//!
//! [`Engine`] has what all of them share, [`Show`] is one of them ready to be drawn, [`Targets`] the pictures it is drawn in.
pub mod messages;
mod pipes;
mod shapes;
pub mod shown;
mod variant;
mod words;

pub use pipes::{Engine, Onto, Ready, Show, Written, PER_METRE};
pub use variant::{Kind, Morph, Variant};
pub use words::{Drawn, Face, Fit, Message, Words, LOWEST, PLACES};

use bytemuck::{Pod, Zeroable};

/// So many tiles become orbs at most; the others only go.
pub const MAX_ORBS: u32 = 24;
/// Tiles and the sheets under them.
pub const MAX_TILES: usize = 40;
/// A closing takes so many seconds at most, from the press to its last spark.
pub const LONGEST: f32 = 3.0;
/// A thanks message, from its first rocket to its last spark.
pub const MESSAGE: [f32; 2] = [14.0, 18.5];

/// So many parts of a background can be quiet at once.
pub const QUIETS: usize = 3;

/// A part of a background that is quiet, for the page's words lie right on it: left, top, right and bottom in the page's points, and how quiet, 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quiet {
    pub at: [f32; 4],
    pub much: f32,
}

/// What a menu shows as one piece, where it stood as it closed. Metres; the picture's part in 0 to 1 (x, y from the top, width, height).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Tile {
    pub at: [f32; 3],
    /// Half its width.
    pub wide: f32,
    pub right: [f32; 3],
    /// Half its height.
    pub high: f32,
    pub up: [f32; 3],
    /// Its corners' radius.
    pub round: f32,
    /// The colour its orb has, linear: see [`vivid`].
    pub color: [f32; 3],
    pub look: f32,
    pub uv: [f32; 4],
}

/// The moment and where it is seen from.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Seconds since the menu closed, or since the background began.
    pub t: f32,
    pub seed: u32,
    /// Between the eyes.
    pub eye: [f32; 3],
    /// Where the user looks, level.
    pub ahead: [f32; 3],
    /// How bright the place is, 0 night to 1 day: light is raised, and hides some of what is behind it.
    pub day: f32,
    /// How quiet it is kept, 0 to 1: behind words.
    pub calm: f32,
    /// How much of it there is, 0 to 1: it comes and goes.
    pub share: f32,
    /// How much darker it is toward the lower edge, 0 to 1, where a page has its words.
    pub wash: f32,
    /// How coarse what it is drawn into is, 0 to 1: in big pixels or characters a spark would be lost, so it is as bright as it was meant there.
    pub coarse: f32,
    /// Of a background: how high the page over it is, in the page's own points; its side menu is as large as ever in a larger window.
    pub high: f32,
    /// Of a background: where the page has words right on it.
    pub quiet: [Quiet; QUIETS],
    /// Of a background: the colours of what it is laid over, linear, as [`vivid`] makes them.
    pub tones: [[f32; 3]; 3],
}

impl Moment {
    /// As one is usually seen: whole, in the dark, in the app's own colours.
    pub fn plain(t: f32, seed: u32, eye: [f32; 3]) -> Self {
        Self { t, seed, eye, ahead: [0.0, 0.0, -1.0], day: 0.0, calm: 0.0, share: 1.0, wash: 0.0, coarse: 0.0, high: 820.0, quiet: [Quiet::default(); QUIETS], tones: [[0.1, 1.0, 0.45], [0.55, 0.2, 1.0], [0.15, 0.6, 1.0]] }
    }
}

/// Where the eye of a background is, metres over nothing in particular: its world has no ground.
pub const WINDOW_EYE: [f32; 3] = [0.0, 1.6, 0.0];

/// An eye's picture: which part of the target it takes (x, y, width, height in pixels, y down), and how it looks.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub rect: [u32; 4],
    pub at: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub ahead: [f32; 3],
    /// The tangents of its left and of its lower edge, and pixels a tangent.
    pub left: f32,
    pub low: f32,
    pub per: f32,
}

impl Eye {
    /// Straight ahead, this many degrees from the lowest to the highest line, yaw to the right and pitch up in degrees.
    pub fn plain(size: [u32; 2], at: [f32; 3], yaw: f32, pitch: f32, tall: f32) -> Self {
        let half = (tall.to_radians() * 0.5).tan();
        let per = size[1] as f32 * 0.5 / half;
        let ((sy, cy), (sp, cp)) = (yaw.to_radians().sin_cos(), pitch.to_radians().sin_cos());
        Self { rect: [0, 0, size[0], size[1]], at, right: [cy, 0.0, sy], up: [-sy * sp, cp, cy * sp], ahead: [sy * cp, sp, -cy * cp], left: -(size[0] as f32) * 0.5 / per, low: -half, per }
    }
}

impl Eye {
    /// How a window looks at the fireworks over its background.
    pub fn window(size: [u32; 2]) -> Self {
        Self::plain(size, WINDOW_EYE, 0.0, 12.0, 50.0)
    }
}

/// The colour of a tile's orb, from the colour the tile has on the screen: as clear and as bright as it can be, and never black.
pub fn vivid(srgb: [f32; 3]) -> [f32; 3] {
    let c = srgb.map(|v| v.clamp(0.0, 1.0).powf(2.2));
    let (most, least) = (c.iter().copied().fold(0.0, f32::max), c.iter().copied().fold(1.0, f32::min));
    // Grey stays white, warm; anything with a colour of its own has more of it.
    let own = ((most - least) / most.max(1e-4) * 1.6).min(1.0);
    if most < 0.002 || own < 0.12 {
        return [1.0, 0.86, 0.68];
    }
    let k = c.map(|v| ((v - least * 0.85) / (most - least * 0.85)).clamp(0.0, 1.0));
    [0, 1, 2].map(|i| k[i] * own + (1.0 - own) * 0.9).map(|v| v * 0.94 + 0.06)
}

/// The pictures everything is drawn in before it is given away; made anew when the size changes.
#[derive(Default)]
pub struct Targets {
    size: [u32; 2],
    kept: Option<Kept>,
}

struct Kept {
    sharp: wgpu::TextureView,
    soft: wgpu::TextureView,
    /// A quarter, an eighth, a sixteenth, a thirty-second.
    spilt: [wgpu::TextureView; 4],
}

impl Targets {
    /// Bytes of graphics memory they take.
    pub fn bytes(&self) -> u64 {
        let all = u64::from(self.size[0]) * u64::from(self.size[1]) * 8;
        self.kept.as_ref().map_or(0, |_| all + all / 16 * 2 + all / 48)
    }
    /// Lets go of them.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    fn of(&mut self, device: &wgpu::Device, size: [u32; 2]) -> &Kept {
        if self.size != size {
            self.kept = None;
            self.size = size;
        }
        self.kept.get_or_insert_with(|| {
            let make = |by: u32| {
                let t = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("fireworks"),
                    size: wgpu::Extent3d { width: size[0].div_ceil(by), height: size[1].div_ceil(by), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                t.create_view(&Default::default())
            };
            Kept { sharp: make(1), soft: make(4), spilt: [make(4), make(8), make(16), make(32)] }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_orb_is_never_dark() {
        for c in [[0.06, 0.25, 0.13], [0.02, 0.02, 0.02], [0.2, 0.2, 0.21], [1.0, 1.0, 1.0], [0.28, 0.18, 0.0]] {
            let v = vivid(c);
            assert!(v.iter().copied().fold(0.0, f32::max) > 0.8, "{c:?} {v:?}");
        }
        // A green tile's orb is green.
        let g = vivid([0.06, 0.25, 0.13]);
        assert!(g[1] > g[0] * 2.0 && g[1] > g[2] * 1.5, "{g:?}");
    }
}
