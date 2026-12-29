//! What is done to a background after it is drawn: rain on the glass before it, then its style (pixels, characters). One pass
//! each over whatever the picture is, a scene or a picture of the person's own; the styles make one texel a cell, so what they
//! keep is a few hundred kilobytes and the window's own composite does the rest.

use super::*;
use crate::background::{Finish, Hand, Key, Style};

pub(super) const COMMON: &str = include_str!("finish_common.wgsl");
/// Its uniforms: view, cover, cell, three colours, edges, eight of a palette, sixteen touches.
const FLOATS: usize = 4 * (7 + PALETTE + super::super::touch::PLACES);
const PALETTE: usize = 8;
/// The steps a channel of a picture's own colours has in pixels.
const STEPS: f32 = 5.0;
/// The rain's picture: a drop's edge is soft, so it needs no more.
const RAIN_PIXELS: f32 = 0.55e6;

/// The cells a style makes over a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::background) struct Grid {
    pub cells: [u32; 2],
    /// The share of them the window shows: whole cells go past its right and bottom edges.
    pub fit: [f32; 2],
}

/// `css` points at `ppp` pixels a point in the cells of `finish`, each a whole number of the screen's pixels.
pub(in crate::background) fn grid(finish: Finish, css: [f32; 2], ppp: f32) -> Option<Grid> {
    let tall = (finish.cell()? * ppp).round().max(1.0);
    let wide = if finish.style == Style::Characters { (tall * 0.6).round().max(1.0) } else { tall };
    let px = css.map(|v| (v * ppp).max(1.0));
    let cells = [(px[0] / wide).ceil().max(1.0), (px[1] / tall).ceil().max(1.0)];
    Some(Grid { cells: cells.map(|v| v as u32), fit: [px[0] / (cells[0] * wide), px[1] / (cells[1] * tall)] })
}

/// The pixels a point a scene is worth drawing at under `finish`: three to a cell say all a cell can show.
pub(super) fn most_density(finish: Finish) -> f32 {
    finish.cell().map_or(f32::INFINITY, |c| (3.0 / c).max(0.5))
}

/// The pipelines of `key`'s finish.
pub(super) fn make(device: &wgpu::Device, made: &mut std::collections::HashMap<&'static str, wgpu::RenderPipeline>, key: Key) {
    let mut add = |name: &'static str, source: &str, entry: &str| {
        made.insert(name, pipeline_at(device, source, "vs_full", entry, &[plain(OUT)], 1));
    };
    if key.rain {
        add("rain-mist", &source("rain-mist"), "fs_main");
        add("rain-glass", &source("rain-glass"), "fs_main");
    }
    match key.style {
        Style::Normal => {}
        Style::Pixels => add("cells", &source("finish-cells"), "fs_pixels"),
        Style::Characters => {
            let _ = letters();
            add("cells", &source("finish-cells"), "fs_characters");
        }
    }
}

/// The characters' atlas and which of them follow an edge, drawn once per process.
pub(in crate::background) fn letters() -> &'static made::Letters {
    static LETTERS: OnceLock<made::Letters> = OnceLock::new();
    LETTERS.get_or_init(made::letters)
}

struct Rain {
    mist: wgpu::TextureView,
    mist_params: wgpu::Buffer,
    mist_group: wgpu::BindGroup,
    glass: wgpu::Texture,
    glass_out: wgpu::TextureView,
    glass_params: wgpu::Buffer,
    glass_group: wgpu::BindGroup,
}

struct Cells {
    out: wgpu::Texture,
    view: wgpu::TextureView,
    params: wgpu::Buffer,
    group: wgpu::BindGroup,
}

/// The passes after a picture, at a window's size.
pub(super) struct Chain {
    rain: Option<Rain>,
    cells: Option<Cells>,
    /// The share of the picture that shows ("cover").
    share: [f32; 2],
    aspect: f32,
}

/// The share of a picture of `size` that fills a window of `css` "cover".
fn cover(size: [f32; 2], css: [f32; 2]) -> [f32; 2] {
    let k = (css[0] / size[0].max(1.0)).max(css[1] / size[1].max(1.0));
    [css[0] / (size[0] * k).max(1e-3), css[1] / (size[1] * k).max(1e-3)]
}

impl Chain {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(device: &wgpu::Device, pipelines: &Made, sampler: &wgpu::Sampler, key: Key, finish: Finish, css: [f32; 2], ppp: f32, small: bool, picture: &wgpu::Texture) -> Self {
        let rain = key.rain.then(|| {
            let area = (css[0] * css[1]).max(1.0);
            let own = if small { (ppp * 0.5).clamp(0.45, 1.0) } else { ppp.min(1.1) };
            let dpr = own.min((RAIN_PIXELS / area).sqrt()).min(most_density(finish));
            let size = css.map(|v| ((v * dpr).round() as u32).max(1));
            let (mist, glass) = (target(device, size.map(|v| (v / 6).max(1)), OUT), target(device, size, OUT));
            let (mist_params, glass_params) = (uniforms(device, FLOATS), uniforms(device, FLOATS));
            let mist_group = bind(device, pipelines.get("rain-mist"), &[(0, Bound::Uniforms(&mist_params)), (1, Bound::Texture(picture)), (2, Bound::Sampler(sampler))]);
            let glass_group = bind(device, pipelines.get("rain-glass"), &[(0, Bound::Uniforms(&glass_params)), (1, Bound::Texture(picture)), (2, Bound::Sampler(sampler)), (3, Bound::Texture(&mist))]);
            Rain { mist: view(&mist), mist_params, mist_group, glass_out: view(&glass), glass, glass_params, glass_group }
        });
        let cells = grid(finish, css, ppp).map(|g| {
            let limit = device.limits().max_texture_dimension_2d.max(1);
            let out = target(device, g.cells.map(|v| v.min(limit)), OUT);
            let params = uniforms(device, FLOATS);
            let from = rain.as_ref().map_or(picture, |r| &r.glass);
            let group = bind(device, pipelines.get("cells"), &[(0, Bound::Uniforms(&params)), (1, Bound::Texture(from)), (2, Bound::Sampler(sampler))]);
            Cells { view: view(&out), out, params, group }
        });
        let share = cover([picture.width() as f32, picture.height() as f32], css);
        Self { rain, cells, share, aspect: css[0] / css[1].max(1.0) }
    }

    /// The last picture it makes; `None` when it makes none.
    pub(super) fn output(&self) -> Option<&wgpu::Texture> {
        self.cells.as_ref().map(|c| &c.out).or(self.rain.as_ref().map(|r| &r.glass))
    }

    pub(super) fn draw(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, backdrop: &Backdrop, moved: f64, hand: &Hand, lit: bool) {
        let [a, b, c] = backdrop.colors.map(rgba);
        let own = backdrop.scene == Scene::Media;
        let peak = backdrop.peak();
        let top = if own { 1.0 } else { f32::from(peak.r().max(peak.g()).max(peak.b())) / 255.0 };
        let params = |size: [u32; 2], share: [f32; 2]| {
            let mut out = [[0.0f32; 4]; FLOATS / 4];
            let count = if backdrop.finish.style == Style::Characters { letters().ramp as f32 } else { STEPS };
            out[0] = [size[0] as f32, size[1] as f32, self.aspect, moved as f32];
            out[1] = [share[0], share[1], top, count];
            out[2] = [0.0, 0.0, if own { 0.0 } else { PALETTE as f32 }, if lit { 1.0 } else { 0.0 }];
            (out[3], out[4], out[5]) = (a, b, c);
            if backdrop.finish.style == Style::Characters {
                out[6] = letters().edges;
            }
            for (to, color) in out[7..7 + PALETTE].iter_mut().zip(palette(backdrop.colors, peak)) {
                *to = rgba(color);
            }
            out[7 + PALETTE..].copy_from_slice(&hand.places);
            out
        };
        let clear = wgpu::Color::BLACK;
        let mut share = self.share;
        if let Some(r) = &self.rain {
            let size = [r.glass.width(), r.glass.height()];
            queue.write_buffer(&r.mist_params, 0, bytemuck::cast_slice(&params(size.map(|v| (v / 6).max(1)), share)));
            queue.write_buffer(&r.glass_params, 0, bytemuck::cast_slice(&params(size, share)));
            pass(encoder, &[&r.mist], clear, pipelines.get("rain-mist"), &r.mist_group, ONCE);
            pass(encoder, &[&r.glass_out], clear, pipelines.get("rain-glass"), &r.glass_group, ONCE);
            // The glass is the window's shape already.
            share = [1.0; 2];
        }
        if let Some(c) = &self.cells {
            queue.write_buffer(&c.params, 0, bytemuck::cast_slice(&params([c.out.width(), c.out.height()], share)));
            pass(encoder, &[&c.view], clear, pipelines.get("cells"), &c.group, ONCE);
        }
    }
}

/// A background's picture with fireworks before it, in the window's shape: what its finish is made of on such a day. Its alpha is how
/// much of each pixel is fireworks.
pub(in crate::background) struct Lit {
    pub(super) picture: wgpu::Texture,
    out: wgpu::TextureView,
    params: wgpu::Buffer,
    group: wgpu::BindGroup,
    behind: wgpu::RenderPipeline,
    how: crate::background::fire::Drawn,
    share: [f32; 2],
    within: crate::background::fire::Within,
}

impl Lit {
    pub(super) fn new(device: &wgpu::Device, sampler: &wgpu::Sampler, finish: Finish, css: [f32; 2], ppp: f32, picture: &wgpu::Texture) -> Self {
        let limit = device.limits().max_texture_dimension_2d.max(1);
        let dpr = if finish.style == Style::Normal { ppp.min(1.1).min((RAIN_PIXELS / (css[0] * css[1]).max(1.0)).sqrt()) } else { ppp.min(most_density(finish)) };
        let own = target(device, css.map(|v| ((v * dpr).round() as u32).clamp(8, limit)), OUT);
        let behind = pipeline(device, &source("before-finish"), "vs_full", &[plain(OUT)], 1);
        let params = uniforms(device, FLOATS);
        let group = bind(device, &behind, &[(0, Bound::Uniforms(&params)), (1, Bound::Texture(picture)), (2, Bound::Sampler(sampler))]);
        let share = cover([picture.width() as f32, picture.height() as f32], css);
        Self { out: view(&own), picture: own, params, group, behind, how: if finish.style == Style::Normal { crate::background::fire::Drawn::Behind } else { crate::background::fire::Drawn::Cells }, share, within: Default::default() }
    }

    pub(super) fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, backdrop: &Backdrop, fire: Option<(&crate::background::Fire, &mut crate::background::fire::Sky)>) {
        let size = [self.picture.width(), self.picture.height()];
        let lays = fire.filter(|(f, _)| f.share > 0.0).and_then(|(f, sky)| sky.ready(device, queue, encoder, &mut self.within, f, self.how, size));
        let mut params = [[0.0f32; 4]; FLOATS / 4];
        params[0] = [size[0] as f32, size[1] as f32, 1.0, 0.0];
        params[1] = [self.share[0], self.share[1], 1.0, 0.0];
        let [a, b, c] = backdrop.colors.map(rgba);
        (params[3], params[4], params[5]) = (a, b, c);
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store };
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.out, depth_slice: None, resolve_target: None, ops })],
            ..Default::default()
        });
        p.set_pipeline(&self.behind);
        p.set_bind_group(0, &self.group, &[]);
        p.draw(0..3, 0..1);
        if let Some(lays) = lays {
            lays.draw(&mut p);
        }
    }
}

/// The eight colours a scene is drawn in as pixels: its own three, the steps between, a shade under and up to its brightest
/// (`peak`: what the veil that keeps words readable reckons with, so never past it).
fn palette([a, b, c]: [Color32; 3], peak: Color32) -> [Color32; PALETTE] {
    let mix = crate::theme::mix;
    [mix(a, Color32::BLACK, 0.45), a, mix(a, b, 0.5), b, mix(b, c, 0.5), c, mix(c, peak, 0.5), peak]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::background::Grain;

    /// Cells are whole pixels of the screen at any scale and cover the window, going past it by less than one.
    #[test]
    fn cells_are_whole_pixels_and_cover_the_window() {
        for style in [Style::Pixels, Style::Characters] {
            for grain in Grain::ALL {
                for ppp in [1.0f32, 1.25, 1.5, 2.0] {
                    let css = [1283.0f32, 817.0];
                    let g = grid(Finish { style, grain, rain: false }, css, ppp).unwrap();
                    for i in 0..2 {
                        let px = css[i] * ppp / (g.cells[i] as f32 * g.fit[i]);
                        assert!((px - px.round()).abs() < 0.01 && px >= 1.0, "{style:?} {grain:?} {ppp}: {px}");
                        assert!(g.fit[i] <= 1.0001 && g.fit[i] > 1.0 - 1.01 / g.cells[i] as f32, "{g:?}");
                    }
                }
            }
        }
        assert_eq!(grid(Finish::default(), [100.0; 2], 1.0), None);
    }

    /// A tall picture in a wide window shows its whole width and the middle of its height.
    #[test]
    fn a_picture_covers_the_window() {
        assert_eq!(cover([500.0, 1000.0], [1000.0, 500.0]), [1.0, 0.25]);
        assert_eq!(cover([1000.0, 500.0], [1000.0, 500.0]), [1.0, 1.0]);
    }
}
