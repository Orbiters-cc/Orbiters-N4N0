//! Orbiters interface toolkit, shared by the desktop window and the VR overlay: the Orbiters look (theme, fonts,
//! icons), springs, the glow background shader, the progressive blur under bars, painting helpers, widgets, the
//! record button, the trail map, toasts, the window that grows out of a card ([`viewer`]) and
//! how such morphs land back on their source ([`morph`]), an offscreen GPU renderer
//! (screenshots), a CPU painter (the VR overlay) and the photo editor's pixels ([`photo`]).

pub mod anim;
pub mod autoscroll;
pub mod blender_logo;
pub mod discord_logo;
pub mod backdrop;
pub mod background;
pub mod blur;
pub mod cells;
pub mod dialog;
pub mod faces;
pub mod feedback;
#[cfg(windows)]
pub mod first_window;
#[cfg(windows)]
pub mod at_work;
#[cfg(windows)]
pub mod no_beep;
pub mod fonts;
pub mod format;
pub mod front;
pub mod glass;
pub mod glow;
pub mod icons;
pub mod layout;
pub mod letters;
pub mod logo;
pub mod look;
pub mod looks;
pub mod see_through;
pub mod surface;
pub mod markdown;
pub mod mirror_glass;
mod meter;
pub mod morph;
pub mod n4n0_face;
pub mod n4n0_logo;
pub mod offscreen;
pub mod own_look;
pub mod paint;
pub mod photo;
pub mod popup;
pub mod quick_press;
pub mod record;
pub mod retro;
pub mod scrollbars;
pub mod shared;
pub mod software;
pub mod steps;
pub mod surroundings;
pub mod svg_glyph;
pub mod text_audit;
pub mod theme;
pub mod toast;
pub mod trail;
pub mod tries;
pub mod turn;
pub mod viewer;
pub mod widgets;

pub use egui;
pub use egui_wgpu;

use std::sync::atomic::{AtomicBool, Ordering};

/// Process-wide Optimized rendering mode flag (`MenuRendering::Optimized`): simplifies heavy visual geometry
/// (squircles -> rounded rects, no drop shadows, no multi-pass header blur, instant springless transitions) to cut
/// resource usage and frame generation time while keeping all features and staying close to Orbiters' look.
static OPTIMIZED_MODE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Per-thread override (`0` = inherit `OPTIMIZED_MODE`, `1` = forced off, `2` = forced on).
    /// Keeps parallel tests and scoped overlay render-style jobs isolated from the process flag.
    static OPTIMIZED_OVERRIDE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Switches `orbiters-ui` into or out of Optimized rendering mode.
#[inline]
pub fn set_optimized(on: bool) {
    OPTIMIZED_MODE.store(on, Ordering::Relaxed);
}

/// Whether a page's head is a plain band: Optimized mode, or the retro theme.
pub fn is_plain() -> bool {
    is_optimized() || retro::on()
}

/// Whether `orbiters-ui` is currently drawing in Optimized rendering mode.
#[inline]
pub fn is_optimized() -> bool {
    match OPTIMIZED_OVERRIDE.with(|c| c.get()) {
        1 => false,
        2 => true,
        _ => OPTIMIZED_MODE.load(Ordering::Relaxed),
    }
}

/// Runs `f` with Optimized rendering mode scoped to `on` on the current thread.
pub fn with_optimized<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let prev = OPTIMIZED_OVERRIDE.with(|c| c.replace(if on { 2 } else { 1 }));
    struct Reset(u8);
    impl Drop for Reset {
        fn drop(&mut self) {
            OPTIMIZED_OVERRIDE.with(|c| c.set(self.0));
        }
    }
    let _reset = Reset(prev);
    f()
}

/// Fonts and style for a context (once, before the first frame).
pub fn install(ctx: &egui::Context) {
    fonts::install(ctx);
    theme::apply(ctx);
    scrollbars::install(ctx);
    // (Before the glass gathers what lies behind it: that is seen in the same corners.)
    looks::install(ctx);
    glass::install(ctx);
}

/// What a renderer draws into, for paint callbacks that build their own pipelines (kept in its callback resources).
#[derive(Clone, Copy, Debug)]
pub struct RenderTarget {
    pub format: egui_wgpu::wgpu::TextureFormat,
    pub msaa_samples: u32,
}

/// To call each frame of a context that can live through a change of language, of font or of colours: it takes them up.
pub fn follow(ctx: &egui::Context) {
    fonts::follow_language(ctx);
    fonts::follow_face(ctx);
    theme::follow(ctx);
}

/// GPU pipelines for a renderer drawing to `format` (once per renderer).
pub fn install_wgpu(device: &egui_wgpu::wgpu::Device, format: egui_wgpu::wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources) {
    resources.insert(RenderTarget { format, msaa_samples });
    glow::install(device, format, msaa_samples, resources);
    blur::install(device, format, msaa_samples, resources);
    backdrop::install(device, format, msaa_samples, resources);
    glass::install_wgpu(device, format, msaa_samples, resources);
    background::install(device, format, msaa_samples, resources);
}

#[cfg(test)]
mod optimized_tests {
    use super::*;

    #[test]
    fn optimized_mode_moves_and_is_shaped_as_normal() {
        let ctx = egui::Context::default();
        // Normal mode: spring moves gradually from initial value toward target.
        with_optimized(false, || {
            let mut value = 0.0;
            ctx.run_ui(egui::RawInput { time: Some(0.0), ..Default::default() }, |ui| {
                anim::set_live(ui.ctx(), true);
                value = anim::spring(ui.ctx(), egui::Id::unique("opt-test-spring"), [0.0], anim::Spring::SNAPPY)[0];
            }).textures_delta.clear();
            assert_eq!(value, 0.0);
            ctx.run_ui(egui::RawInput { time: Some(0.016), ..Default::default() }, |ui| {
                anim::set_live(ui.ctx(), true);
                value = anim::spring(ui.ctx(), egui::Id::unique("opt-test-spring"), [1.0], anim::Spring::SNAPPY)[0];
            }).textures_delta.clear();
            assert!(value < 1.0, "Normal mode animates smoothly: {value}");
        });

        // Optimized (batch 1235, as smooth and as sharp as Normal): springs move, corners are squircles; no shadow, no looping decoration, and
        // what is in progress still turns.
        with_optimized(true, || {
            let mut value = 0.0;
            let mut clk = [-1.0; 2];
            ctx.run_ui(egui::RawInput { time: Some(0.016), ..Default::default() }, |ui| {
                anim::set_live(ui.ctx(), true);
                anim::spring(ui.ctx(), egui::Id::unique("opt-test-spring-fast"), [0.0], anim::Spring::SNAPPY);
                anim::working(ui.ctx());
            }).textures_delta.clear();
            let mut out = ctx.run_ui(egui::RawInput { time: Some(0.032), ..Default::default() }, |ui| {
                anim::set_live(ui.ctx(), true);
                assert!(anim::is_live(ui.ctx()));
                value = anim::spring(ui.ctx(), egui::Id::unique("opt-test-spring-fast"), [1.0], anim::Spring::SNAPPY)[0];
                clk = [anim::clock(ui.ctx(), 60.0), anim::working(ui.ctx())];
                let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(120.0, 60.0));
                paint::fill_squircle(ui.painter(), rect, 16.0, egui::Color32::WHITE);
                paint::shadow(ui.painter(), rect, 16.0, egui::Vec2::ZERO, 8.0, 0.0, egui::Color32::BLACK);
            });
            out.textures_delta.clear();
            assert!(value > 0.0 && value < 1.0, "Optimized animates as Normal: {value}");
            assert!(clk[0] == 0.0 && clk[1] > 0.0, "decorations stand, work in progress turns: {clk:?}");
            assert!(out.shapes.len() == 1, "one squircle and no shadow: {}", out.shapes.len());
            assert!(matches!(out.shapes[0].shape, egui::Shape::Mesh(_)), "Normal's squircle");
        });
    }
}
