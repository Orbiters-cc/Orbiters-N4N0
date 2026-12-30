//! The launching show in N4N0's window ([`crate::launching`]): over Home, from the press on Play until VRChat's own window is there, or, for a
//! start in VR, until the headset has it ([`crate::overlay::launching`]: SteamVR takes a while to come up, and the window is what is seen until
//! then). The same pictures in the same order, one becoming the next behind the same wave ([`crate::overlay::worlds::show::Queue`]).
//!
//! Drawn by the 3D view's renderer on the window's own device, at a small size and an easy pace ([`PACE`], [`PIXELS`]): VRChat is starting
//! beside it. Without a graphics card for it, or with the interface on Optimized, there is the night alone, painted. It is Home's: whoever goes
//! to another page has that page.

use crate::gpu::Handles;
use crate::launching::{self, Card, Facts, Part, Says, Show};
use crate::overlay::worlds::{catalog::Capture, show::Queue, view::CHANGE};
use crate::pages::splats::Blit;
use crate::pages::Job;
use crate::state::Snapshot;
use eframe::egui_wgpu::{self, wgpu};
use egui::{pos2, Color32, Id, Key, Order, Painter, Rect, Sense};
use orbiters_core::launcher::{Action, Game, LaunchMode};
use orbiters_core::locks::*;
use orbiters_reconstruct::camera::Camera;
use orbiters_reconstruct::change_gpu::{Changing, Kernels, Wave};
use orbiters_reconstruct::gpu::{Gpu, Target};
use orbiters_ui::{front, theme};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A picture this often at most.
const PACE: Duration = Duration::from_millis(40);
/// Of this many pixels at most, on a graphics card and on the processor's own.
const PIXELS: [f32; 2] = [900_000.0, 360_000.0];
/// How long one stays once it is whole.
const STAYS: Duration = Duration::from_millis(5000);
/// How long the pictures take to come out of the dark, and to go back into it.
const FADES: f32 = 0.6;
/// The first frames of a renderer are empty: its ring of frames in flight.
const SETTLES: u8 = 5;
/// VRChat's window is looked for this often.
const LOOKS: Duration = Duration::from_millis(250);
const FOV: f32 = 1.05;
/// How far the view leans to each side, and how long one way and back takes: enough to see that the place is deep.
const LEANS: f32 = 0.05;
const LEAN_S: f32 = 26.0;

pub struct LaunchingWindow {
    desktop: Show,
    vr: Show,
    stage: Option<Stage>,
    /// The start that had its pictures.
    pictured: Option<u64>,
    looked: Option<(Instant, bool)>,
}

impl Default for LaunchingWindow {
    fn default() -> Self {
        Self { desktop: Show::new(LaunchMode::Desktop), vr: Show::new(LaunchMode::Vr), stage: None, pictured: None, looked: None }
    }
}

impl LaunchingWindow {
    /// Whether VRChat's own window is on the screen.
    fn vrchat_is_there(&mut self, snap: &Snapshot, now: Instant) -> bool {
        let Some(pid) = snap.vrchat.pid.filter(|_| matches!(snap.launcher.game, Game::Running(_))) else {
            self.looked = None;
            return false;
        };
        match self.looked {
            Some((at, there)) if now.saturating_duration_since(at) < LOOKS => there,
            _ => {
                let there = crate::overlay::orbit::vrchat_window_shows(pid);
                self.looked = Some((now, there));
                there
            }
        }
    }

    /// One frame of it over `rect`, the page under the title bar. `home`: Home is the page.
    pub fn show(&mut self, ctx: &egui::Context, ctl: &crate::backend::Ctl, snap: &Snapshot, gpu: Option<&Handles>, rect: Rect, home: bool) {
        let now = Instant::now();
        let there = self.vrchat_is_there(snap, now);
        // (The headset has a start in VR as soon as the overlay is in it; it says there what comes of it.)
        let desktop = self.desktop.step(&Facts { over_page: true, ..Facts::of(snap, there, now) });
        let vr = self.vr.step(&Facts { over_page: true, ..Facts::of(snap, there || snap.steamvr.overlay, now) });
        let (frame, in_vr) = if desktop.ground > 0.0 || desktop.says.is_some() { (desktop, false) } else { (vr, true) };
        if !home || frame.ground <= 0.0 && frame.says.is_none() {
            // (Back on Home while it still starts, the pictures come again.)
            if self.stage.take().is_some() && !home {
                self.pictured = None;
            }
            return;
        }
        let still = snap.settings.reduce_motion || crate::appearance::system_reduces_motion();
        let plain = snap.settings.orbit.rendering.is_optimized();
        if frame.pictures && self.pictured != Some(frame.id) && frame.ground > 0.5 {
            self.pictured = Some(frame.id);
            self.stage = gpu.filter(|_| !plain).map(|g| Stage::begin(ctx, g, still));
        }
        if frame.ground <= 0.5 && !frame.pictures {
            self.stage = None;
        }
        let card = frame.says.clone().map(|says| Card { id: frame.id, says, world: self.stage.as_ref().and_then(|s| s.world()).map(str::to_owned) });
        let pressed = self.draw(ctx, rect, frame.ground, card.as_ref(), still);
        if let Some(part) = pressed {
            let show = if in_vr { &mut self.vr } else { &mut self.desktop };
            show.hide(now);
            if part == Part::Again {
                ctl.launcher(Action::StartAgain);
            }
        }
        if frame.ground > 0.0 || matches!(frame.says, Some(Says::Starting | Says::Loading)) {
            ctx.request_repaint_after(PACE);
        } else {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn draw(&mut self, ctx: &egui::Context, rect: Rect, ground: f32, card: Option<&Card>, still: bool) -> Option<Part> {
        let spot = card.map(|c| {
            let size = c.size();
            Rect::from_min_size(pos2((rect.center().x - size.x / 2.0).round(), (rect.bottom() - 36.0 - size.y).round()), size)
        });
        // Its own ground takes what is pressed; a card alone leaves the page free.
        let covers = ground > 0.5;
        let place = if ground > 0.0 { rect } else { spot? };
        let mut pressed = None;
        let area = front::area(ctx, Id::unique("launching-show"), Order::Middle, covers).fixed_pos(place.min).constrain(false).interactable(covers || card.is_some());
        area.show(ctx, |ui| {
            // (A press beside the card is nothing: the page under it is not reached by it.)
            ui.allocate_rect(place, Sense::click());
            let p = ui.painter().with_clip_rect(place);
            if ground > 0.0 {
                let dark = theme::ink_950();
                // First the dark, then what is in it: they go the other way round.
                p.rect_filled(rect, 0.0, theme::alpha(dark, (ground * 2.0).min(1.0)));
                let lit = (ground * 2.0 - 1.0).clamp(0.0, 1.0);
                let shown = self.stage.as_mut().map_or(0.0, |s| s.turn(ctx, &p, rect)) * lit;
                if shown < 1.0 {
                    p.rect_filled(rect, 0.0, theme::alpha(dark, if self.stage.is_some() && shown > 0.0 { 1.0 - shown } else { 0.0 }));
                    if shown <= 0.0 {
                        stars(&p, rect, if still { 0.0 } else { ctx.input(|i| i.time) as f32 }, lit);
                    }
                }
            }
            let (Some(card), Some(spot)) = (card, spot) else { return };
            let hand = ui.input(|i| i.pointer.latest_pos());
            let hover = hand.filter(|at| spot.contains(*at)).and_then(|at| card.part_at(pos2(at.x - spot.left(), at.y - spot.top())));
            if hover.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            // (Each part is a button of its own: the keyboard and a screen reader find it.)
            for (part, r) in card.parts() {
                let r = r.translate(spot.min.to_vec2());
                let button = ui.interact(r, Id::unique(("launching-part", part)), Sense::click());
                button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, card.part_name(part)));
                if button.clicked() {
                    pressed = Some(part);
                }
            }
            launching::paint(&p, spot.min, 1.0, 0.94, card, hover);
        });
        if covers && ctx.input(|i| i.key_pressed(Key::Escape)) {
            pressed = Some(Part::Hide);
        }
        pressed
    }
}

/// A few points of light on the dark: before the first picture, and all there is where no graphics card draws them.
fn stars(p: &Painter, rect: Rect, time: f32, lit: f32) {
    for i in 0..90_u32 {
        let of = |salt: u32| {
            let h = (i.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b)).wrapping_mul(0xc2b2_ae35);
            (h ^ (h >> 15)) as f32 / u32::MAX as f32
        };
        let drift = time * (0.0015 + 0.004 * of(3));
        let at = pos2(rect.left() + (of(1) + drift).fract() * rect.width(), rect.top() + of(2) * rect.height());
        let breath = 0.55 + 0.45 * (time * (0.3 + 0.5 * of(4)) + of(5) * 6.3).sin();
        p.circle_filled(at, 0.7 + 1.1 * of(6).powi(3), Color32::from_white_alpha((lit * breath * (60.0 + 120.0 * of(7))) as u8));
    }
}

/// How the view stands: at the start eye of a light copy, looking its way, leaning slowly to each side (`time` 0: straight).
fn camera(time: f32, size: (u32, u32)) -> Camera {
    let side = (time * std::f32::consts::TAU / LEAN_S).sin();
    let eye = [side * LEANS * 3.0, 1.6, 0.0];
    Camera::look(eye, [-side * LEANS, -0.03, 1.0], [0.0, 1.0, 0.0], FOV, size.0, size.1)
}

/// The size it is drawn at for `rect` of `ppp` pixels a point: its shape, within `most` pixels.
fn within(rect: Rect, ppp: f32, most: f32) -> (u32, u32) {
    let (w, h) = (rect.width() * ppp, rect.height() * ppp);
    let k = (most / (w * h).max(1.0)).sqrt().min(1.0);
    (((w * k) as u32).max(16), ((h * k) as u32).max(16))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// For the renderer or the next picture.
    Waits,
    /// Loaded; its first frames are not seen yet.
    Settles,
    Changes(Instant),
    Stays(Instant),
    /// Reduced motion: into the dark, for the next to be put in.
    Fades,
}

/// The pictures while they show, and what draws them.
struct Stage {
    queue: Queue,
    calm: bool,
    /// The renderer being made, on a thread of its own: its programs take a moment.
    making: Job<Result<(Gpu, Arc<Kernels>), String>>,
    drawn: Option<Arc<Mutex<Drawn>>>,
    step: Step,
    farthest: f32,
    /// One was whole already: what is put in after it is not seen being put in.
    any: bool,
    seen: f32,
    began: Instant,
    last: Instant,
    most: f32,
}

impl Stage {
    fn begin(ctx: &egui::Context, gpu: &Handles, calm: bool) -> Self {
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let making = Job::spawn(ctx, move || {
            let kernels = Arc::new(Kernels::new(&device));
            Ok((Gpu::renderer(device, queue), kernels))
        });
        let now = Instant::now();
        Self { queue: Queue::begin(calm), calm, making, drawn: None, step: Step::Waits, farthest: 1.0, any: false, seen: 0.0, began: now, last: now, most: PIXELS[usize::from(gpu.adapter.integrated)] }
    }

    fn world(&self) -> Option<&str> {
        self.queue.world().filter(|_| self.any || matches!(self.step, Step::Changes(_)))
    }

    /// What follows, and how much of the pictures is seen (0: nothing yet).
    fn turn(&mut self, ctx: &egui::Context, p: &Painter, rect: Rect) -> f32 {
        let now = Instant::now();
        let passed = now.saturating_duration_since(std::mem::replace(&mut self.last, now)).as_secs_f32().min(0.1);
        if self.drawn.is_none() {
            if let Some(Ok((gpu, kernels))) = self.making.take() {
                self.drawn = Some(Arc::new(Mutex::new(Drawn { gpu, kernels, changing: None, target: None, load: None, wave: None, frames: 0, error: false })));
            }
        }
        self.queue.turn();
        let Some(drawn) = self.drawn.clone() else { return 0.0 };
        let (frames, error) = {
            let d = drawn.locked();
            (d.frames, d.error)
        };
        if error {
            return 0.0;
        }
        self.step = match self.step {
            Step::Waits => match self.queue.take() {
                Some(both) => {
                    self.farthest = both.farthest();
                    drawn.locked().put(both);
                    Step::Settles
                }
                None => Step::Waits,
            },
            Step::Settles if frames >= SETTLES => if self.calm { self.whole(now) } else { Step::Changes(now) },
            Step::Changes(since) if now.saturating_duration_since(since) >= CHANGE => self.whole(now),
            Step::Stays(since) if now.saturating_duration_since(since) >= STAYS && self.queue.is_ready() => if self.calm { Step::Fades } else { Step::Waits },
            Step::Fades if self.seen <= 0.0 => Step::Waits,
            step => step,
        };
        let dark = matches!(self.step, Step::Fades) || matches!(self.step, Step::Waits | Step::Settles) && (self.calm || !self.any);
        self.seen = (self.seen + (if dark { -passed } else { passed }) / FADES).clamp(0.0, 1.0);
        let wave = (!self.calm).then(|| {
            let t = match self.step {
                Step::Changes(since) => now.saturating_duration_since(since).as_secs_f32() / CHANGE.as_secs_f32(),
                Step::Stays(_) | Step::Waits => 1.0,
                _ => 0.0,
            };
            Wave::at(t, [0.0; 3], self.farthest, crate::overlay::launching::wave_light())
        });
        drawn.locked().wave = wave;
        let time = if self.calm { 0.0 } else { now.saturating_duration_since(self.began).as_secs_f32() };
        let camera = camera(time, within(rect, ctx.pixels_per_point(), self.most));
        p.add(egui_wgpu::Callback::new_paint_callback(rect, Shown { drawn, camera }));
        // (Under the dark until then: drawn, so that its first frames are behind it.)
        self.seen.max(0.001)
    }

    fn whole(&mut self, now: Instant) -> Step {
        self.any = true;
        // (With reduced motion, one night does not fade to dark for another.)
        if !(self.calm && self.queue.only_nights()) {
            self.queue.get_next();
        }
        Step::Stays(now)
    }
}

/// The renderer and what it draws into, shared with the paint callback.
struct Drawn {
    gpu: Gpu,
    kernels: Arc<Kernels>,
    changing: Option<Changing>,
    target: Option<((u32, u32), wgpu::TextureView, wgpu::BindGroup)>,
    /// Put in at the next frame.
    load: Option<Arc<Capture>>,
    wave: Option<Wave>,
    /// Frames since then.
    frames: u8,
    error: bool,
}

impl Drawn {
    fn put(&mut self, both: Arc<Capture>) {
        (self.load, self.frames) = (Some(both), 0);
    }

    fn frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, blit: &Blit, camera: &Camera) -> anyhow::Result<()> {
        if let Some(both) = self.load.take() {
            self.gpu.upload(&both.gaussians);
            self.gpu.set_sky(both.sky.as_ref().map(|s| (s.width, s.rgb.as_slice())))?;
            self.changing = both.change.as_ref().zip(both.sky.as_ref()).and_then(|(c, from)| Changing::new(device, queue, self.kernels.clone(), &self.gpu, c.split, Some((&from.rgb, &c.to))));
        }
        if let (Some(changing), Some(wave)) = (self.changing.as_mut(), self.wave.as_ref()) {
            changing.set(wave);
        }
        let size = (camera.width, camera.height);
        if self.target.as_ref().is_none_or(|t| t.0 != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("launching show"), // i18n: not shown
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let group = blit.bind_group(device, &view);
            self.target = Some((size, view, group));
        }
        self.gpu.step(camera, crate::overlay::worlds::render::BACKGROUND, Target::None, None)?;
        if let Some((_, view, _)) = &self.target {
            self.gpu.present(view);
        }
        self.frames = self.frames.saturating_add(1);
        Ok(())
    }
}

struct Shown {
    drawn: Arc<Mutex<Drawn>>,
    camera: Camera,
}

impl egui_wgpu::CallbackTrait for Shown {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, _screen: &egui_wgpu::ScreenDescriptor, _encoder: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        if let Some(blit) = Blit::of(device, resources) {
            blit.follow(device, queue);
            let mut d = self.drawn.locked();
            if let Err(e) = d.frame(device, queue, blit, &self.camera) {
                log_warn!("launching show: the window goes on without pictures: {e:#}", e = e);
                d.error = true;
            }
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let (Some(blit), d) = (resources.get::<Blit>(), self.drawn.locked()) else { return };
        if let Some((_, _, group)) = d.target.as_ref() {
            blit.draw(pass, group);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{vec2, Pos2};

    #[test]
    fn it_is_drawn_small_in_the_window_s_own_shape() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1040.0, 780.0));
        for (ppp, most) in [(1.0, PIXELS[0]), (2.0, PIXELS[0]), (1.5, PIXELS[1])] {
            let (w, h) = within(rect, ppp, most);
            assert!((w * h) as f32 <= most && (w as f32 / h as f32 - 1040.0 / 780.0).abs() < 0.01, "{w}x{h}");
        }
        assert_eq!(within(rect, 1.0, PIXELS[0]), (1040, 780), "never larger than it is");
    }

    /// It looks the way the pictures begin, and leans without turning the place round.
    #[test]
    fn the_view_leans_a_little_and_comes_back() {
        let ahead = |t: f32| camera(t, (640, 480)).r[2];
        assert!((ahead(0.0)[2] - 1.0).abs() < 0.01);
        for i in 0..100 {
            let f = ahead(i as f32 * 0.5);
            assert!(f[2] > 0.99, "{f:?}");
        }
        assert!((ahead(LEAN_S)[0] - ahead(0.0)[0]).abs() < 1e-3);
    }
}
