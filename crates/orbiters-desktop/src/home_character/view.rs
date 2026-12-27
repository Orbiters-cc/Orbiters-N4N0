//! The character in the window: made beside the interface (its meshes and pictures on a worker), drawn with the window's own
//! graphics device behind what the page paints after it, lit by the window's background as it is drawn, and touched with the
//! pointer. It never turns.
//!
//! It is drawn only by a page that asks ([`View::show`]), at most [`RATE`] times a second, and at half of that where the
//! window is not in use or runs on a battery ([`Pace`]). A frame between two of those shows the picture there is.

use crate::gpu::Handles;
use eframe::egui_wgpu::wgpu;
use egui::{pos2, vec2, Context, CursorIcon, Id, Rect, Sense, TextureId, Ui};
use orbiters_character::acts::{Act, ACTS};
use orbiters_character::format::Character;
use orbiters_character::glam::{Vec2, Vec3};
use orbiters_character::light::{Light, Surroundings};
use orbiters_character::measure::Missing;
use orbiters_character::player::Player;
use orbiters_character::stage::{Area, Pipes, Shot, Sight, Stage};
use orbiters_i18n::tr;
use orbiters_ui::{anim, surroundings};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Pictures a second at most.
const RATE: f64 = 60.0;
/// The pointer is looked at this long after it last moved.
const LOOKED_AT: f32 = 3.0;

/// Where the character stands, in points: the free column between the page's cards, and the ground's height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lane {
    pub left: f32,
    pub right: f32,
    /// The ground's y.
    pub floor: f32,
    /// How tall the character is drawn, from the ground to the top of its head (ears go over it).
    pub height: f32,
}

/// What a page may say of the ground behind it. The light is read from the window's background itself
/// ([`orbiters_ui::surroundings`]), so there is nothing to say today.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {}

/// What the window knows that the view has to: told once a frame, before the page ([`tell`]).
#[derive(Clone)]
pub struct Window {
    pub gpu: Handles,
    /// Motion is not wanted: it stands still.
    pub still: bool,
    /// The graphics card is needed elsewhere (VRChat in VR), or the computer saves its battery: the picture there is stays.
    pub paused: bool,
    /// On a battery.
    pub sparing: bool,
}

fn window_id() -> Id {
    Id::unique("home-character-window")
}

pub fn tell(ctx: &Context, window: Window) {
    ctx.data_mut(|d| d.insert_temp(window_id(), Arc::new(window)));
}

fn told(ctx: &Context) -> Option<Arc<Window>> {
    ctx.data(|d| d.get_temp(window_id()))
}

/// Seconds between two pictures; none: what is there stays.
fn pace(w: &Window, focused: bool, used: bool) -> Option<f64> {
    if w.still || w.paused {
        None
    } else if !focused || w.sparing || !used {
        Some(2.0 / RATE)
    } else {
        Some(1.0 / RATE)
    }
}

/// On the graphics card.
struct Made {
    stage: Stage,
    player: Player,
    /// Its picture as egui knows it, and which one that is.
    shown: Option<(TextureId, wgpu::Texture)>,
    /// Where on the page (pixels) that lies.
    at: Option<Area>,
    drawn: Option<(Shot, Light)>,
    when: f64,
    /// It stood still for a while: posed once.
    posed: bool,
}

/// On its way: what the worker says, and how to stop it.
struct Making {
    said: Receiver<Result<(Stage, Player), Missing>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The bone of a PhysBone the pointer is over or holds: which chain, which of its bones, and how far from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hold {
    chain: usize,
    bone: usize,
    depth: f32,
}

/// The character of one window.
pub struct View {
    character: Option<Arc<Character>>,
    act: &'static Act,
    /// Another animation was asked for since the last picture.
    again: bool,
    made: Option<Made>,
    making: Option<Making>,
    pipes: Option<Arc<Pipes>>,
    gpu: Option<Handles>,
    /// It stood there since this avatar came: a page keeps its place while it is made again.
    stood: bool,
    failed: Option<Missing>,
    light: Option<Light>,
    held: Option<Hold>,
    pointer: Option<(egui::Pos2, f32)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            character: None,
            act: &ACTS[0],
            again: false,
            made: None,
            making: None,
            pipes: None,
            gpu: None,
            stood: false,
            failed: None,
            light: None,
            held: None,
            pointer: None,
        }
    }
}

impl View {
    pub fn new() -> Self {
        Self::default()
    }

    /// Another avatar, or none. Its pictures and buffers are made on a worker; the one before stays until the new one is ready.
    pub fn set_character(&mut self, ctx: &Context, c: Option<Arc<Character>>) {
        self.making = None;
        self.failed = None;
        self.character = c;
        if self.character.is_none() {
            self.stood = false;
            self.sleep();
        } else {
            self.make(ctx);
        }
    }

    /// Plays an animation's intro from the start, then its idle ([`orbiters_character::ANIMATIONS`]).
    pub fn play(&mut self, id: &str) {
        if let Some(act) = orbiters_character::acts::act(id) {
            (self.act, self.again) = (act, true);
        }
    }

    /// It is drawn (or will be again in a moment, after [`View::sleep`]).
    pub fn ready(&self) -> bool {
        self.stood && self.failed.is_none()
    }

    /// Why the avatar cannot be shown, in the person's words.
    pub fn failed(&self) -> Option<&str> {
        self.failed.map(|m| match m {
            Missing::Hips => tr("This avatar has no hips to stand on."),
            Missing::Head => tr("This avatar has no head."),
            Missing::Arms => tr("This avatar is missing an arm."),
            Missing::Legs => tr("This avatar is missing a leg."),
            Missing::NotStanding => tr("This avatar doesn't stand on its feet."),
            Missing::Mesh => tr("There is nothing to see of this avatar."),
        })
    }

    /// Lets go of everything on the graphics card (Home left, the window minimised). [`View::show`] makes it again.
    pub fn sleep(&mut self) {
        (self.making, self.pipes, self.light, self.held, self.pointer) = (None, None, None, None, None);
        self.let_go();
        self.gpu = None;
    }

    fn let_go(&mut self) {
        if let (Some(Made { shown: Some((id, _)), .. }), Some(gpu)) = (self.made.take(), &self.gpu) {
            gpu.textures.write().free_texture(&id);
        }
    }

    /// Has the worker make what the graphics card needs.
    fn make(&mut self, ctx: &Context) {
        let (Some(w), Some(c), None) = (told(ctx), self.character.clone(), &self.making) else { return };
        let pipes = self.pipes.get_or_insert_with(|| Arc::new(Pipes::new(&w.gpu.device))).clone();
        self.gpu = Some(w.gpu.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, said) = channel();
        let (device, queue, ctx, told_to) = (w.gpu.device.clone(), w.gpu.queue.clone(), ctx.clone(), stop.clone());
        let spawned = std::thread::Builder::new().name("home-character-view".into()).spawn(move || {
            let began = Instant::now();
            let made = Stage::new(&device, &queue, pipes, &c, &|| told_to.load(Ordering::Relaxed));
            drop(c);
            let said = match made {
                Ok(Some(made)) => {
                    log_info!("home character: made in {ms} ms", ms = began.elapsed().as_millis()); // i18n: not shown (the log)
                    Ok(made)
                }
                Ok(None) => return,
                Err(why) => {
                    log_info!("home character: not shown: {why}", why = why); // i18n: not shown (the log)
                    Err(why)
                }
            };
            let _ = tx.send(said);
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.making = Some(Making { said, stop });
        }
    }

    /// What the worker made.
    fn take(&mut self) {
        let Some(making) = &self.making else { return };
        match making.said.try_recv() {
            Ok(Ok((stage, player))) => {
                // The same avatar saved again goes on where it was; its picture is replaced in place.
                let time = self.made.as_ref().filter(|_| self.stood && !self.again).map(|m| m.player.time);
                let shown = self.made.take().and_then(|m| m.shown);
                let mut player = player;
                player.play(self.act);
                if let Some(t) = time {
                    player.seek(t);
                }
                self.made = Some(Made { stage, player, shown, at: None, drawn: None, when: f64::NEG_INFINITY, posed: false });
                (self.stood, self.again, self.held, self.making) = (true, false, None, None);
            }
            Ok(Err(why)) => {
                self.let_go();
                (self.failed, self.stood, self.making) = (Some(why), false, None);
            }
            Err(TryRecvError::Disconnected) => self.making = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Draws the character into `page`, behind what is painted after it. Takes the pointer only over ears, a tail and other
    /// PhysBones one may grab, in its own lane; everything on the page above it wins.
    pub fn show(&mut self, ui: &mut Ui, page: Rect, lane: Lane, _ground: &Ground) {
        let ctx = ui.ctx().clone();
        let Some(window) = told(&ctx) else { return };
        self.take();
        if self.made.is_none() && self.making.is_none() && self.failed.is_none() {
            self.make(&ctx);
        }
        let Some(made) = &mut self.made else { return };
        let ppp = ctx.pixels_per_point();
        // (The picture is drawn pixel for pixel.)
        let origin = pos2((page.left() * ppp).round() / ppp, (page.top() * ppp).round() / ppp);
        let shot = Shot {
            page: [(page.right() - origin.x) * ppp, (page.bottom() - origin.y) * ppp],
            x: ((lane.left + lane.right) * 0.5 - origin.x) * ppp,
            floor: (lane.floor - origin.y) * ppp,
            tall: lane.height * ppp,
        };
        if shot.page.iter().any(|s| *s < 8.0) || shot.tall < 8.0 {
            return;
        }
        let seen = surroundings::look(ui.painter(), &window.gpu.textures);
        let to = seen.map(|p| {
            let [x0, y0, x1, y1] = p.area;
            let across = |x: f32| (x - x0) / (x1 - x0).max(1.0);
            let down = |y: f32| (y - y0) / (y1 - y0).max(1.0);
            let s = Surroundings { width: p.width, height: p.height, pixels: p.pixels.clone() };
            s.light([across(lane.left), across(lane.right)], down(lane.floor - lane.height), down(lane.floor))
        });
        let (now, focused) = ctx.input(|i| (i.time, i.viewport().focused.unwrap_or(true)));
        let every = pace(&window, focused, !anim::is_resting(&ctx) || self.held.is_some());
        let since = now - made.when;
        // (A frame that comes a little early is that one: the screen's own beat is not ours.)
        let due = every.is_some_and(|e| since >= e * 0.75);
        let dt = if since.is_finite() { since.clamp(0.0, 0.1) as f32 } else { 0.0 };
        if self.again {
            made.player.play(self.act);
            (self.again, self.held, made.posed) = (false, None, false);
        }
        if every.is_some() {
            touch(ui, made, &shot, origin, lane, page, &mut self.held, &mut self.pointer, if due { dt } else { 0.0 });
            made.posed = false;
        } else if !made.posed {
            // Standing still, as it does after its intro.
            made.player.seek(made.player.act().intro_len + made.player.act().crossfade);
            made.posed = true;
            made.drawn = None;
        }
        match (&mut self.light, to) {
            (Some(l), Some(to)) if every.is_some() => {
                if due {
                    l.follow(to, dt);
                }
            }
            (l, Some(to)) => *l = Some(to),
            (Some(_), None) => {}
            // (Its first picture waits for the light it stands in: a frame or three.)
            (None, None) => {
                ctx.request_repaint();
                return;
            }
        }
        let light = self.light.unwrap_or_default();
        if due || made.drawn != Some((shot, light)) {
            if due {
                made.player.advance(dt);
                made.when = now;
            }
            draw(made, &window.gpu, &light, &shot);
            made.drawn = Some((shot, light));
        }
        if let (Some((id, texture)), Some(at)) = (&made.shown, made.at) {
            let rect = Rect::from_min_size(origin + vec2(at.x as f32, at.y as f32) / ppp, vec2(at.width as f32, at.height as f32) / ppp);
            let uv = Rect::from_min_max(egui::Pos2::ZERO, pos2(at.width as f32 / texture.width() as f32, at.height as f32 / texture.height() as f32));
            ui.painter().with_clip_rect(page.intersect(ui.clip_rect())).image(*id, rect, uv, egui::Color32::WHITE);
        }
        if let Some(e) = every {
            ctx.request_repaint_after(Duration::from_secs_f64((made.when + e - now).max(0.0)));
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// Its picture at this moment.
fn draw(made: &mut Made, gpu: &Handles, light: &Light, shot: &Shot) {
    let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("home character") }); // i18n: not shown (a debug label of the graphics driver)
    made.at = made.stage.draw(&gpu.device, &gpu.queue, &mut encoder, &made.player, light, shot);
    gpu.queue.submit([encoder.finish()]);
    let (Some((view, _)), Some(texture)) = (made.stage.picture(), made.stage.picture_texture()) else { return };
    match &mut made.shown {
        Some((_, known)) if known == texture => {}
        Some((id, known)) => {
            gpu.textures.write().update_egui_texture_from_wgpu_texture(&gpu.device, view, wgpu::FilterMode::Linear, *id);
            *known = texture.clone();
        }
        None => {
            let id = gpu.textures.write().register_native_texture(&gpu.device, view, wgpu::FilterMode::Linear);
            made.shown = Some((id, texture.clone()));
        }
    }
}

/// The nearest end of a bone one may take, under this ray.
fn reach(player: &Player, eye: Vec3, dir: Vec3) -> Option<Hold> {
    let u = player.rig.unit;
    let mut best: (f32, Option<Hold>) = (1.0, None);
    for (chain, c) in player.chains().iter().enumerate().filter(|(_, c)| c.grabbable()) {
        for (bone, _, from, to) in c.bones(&player.skel) {
            let depth = (to - eye).dot(dir);
            // Long bones carry thick fur: they are caught from farther. 1 is the edge of what counts.
            let off = (eye + dir * depth).distance(to) / (0.05 * u + from.distance(to) * 0.6);
            if depth > 0.0 && off < best.0 {
                best = (off, Some(Hold { chain, bone, depth }));
            }
        }
    }
    let mut hold = best.1?;
    // The solver turns only the bone that is held and lets the rest trail: one two nearer the root is held, so that a good part
    // of an ear or a tail comes along. Never the first one, which hardly bends.
    let c = &player.chains()[hold.chain];
    let above = |b: usize| c.bones(&player.skel).find(|l| l.0 == b).and_then(|l| l.1);
    for _ in 0..2 {
        match above(hold.bone) {
            Some(up) if above(up).is_some() => hold.bone = up,
            _ => break,
        }
    }
    Some(hold)
}

/// The pointer: the eyes may follow it, and it takes hold of what one may grab.
#[allow(clippy::too_many_arguments)]
fn touch(ui: &mut Ui, made: &mut Made, shot: &Shot, origin: egui::Pos2, lane: Lane, page: Rect, held: &mut Option<Hold>, pointer: &mut Option<(egui::Pos2, f32)>, dt: f32) {
    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let at = ctx.input(|i| i.pointer.latest_pos()).filter(|p| held.is_some() || page.contains(*p));
    let still = match (at, &pointer) {
        (Some(p), Some((q, still))) if p == *q => still + dt,
        (Some(_), _) => 0.0,
        (None, _) => LOOKED_AT,
    };
    *pointer = at.map(|p| (p, still));
    let u = made.player.rig.unit;
    let ray = at.map(|p| Sight::new(&made.player, shot).ray(Vec2::new(p.x - origin.x, p.y - origin.y) * ppp));
    // Its lane alone: what lies beside it on the page is the page's.
    let over = match (at, ray, &held) {
        (_, _, Some(_)) => *held,
        (Some(p), Some((eye, dir)), None) if (lane.left..=lane.right).contains(&p.x) && !ctx.input(|i| i.pointer.any_down() && !i.pointer.any_pressed()) => reach(&made.player, eye, dir),
        _ => None,
    };
    if let (Some(hold), Some(p)) = (over, at) {
        let r = ui.interact(Rect::from_center_size(p, vec2(24.0, 24.0)), Id::unique("home-character-grab"), Sense::drag());
        let down = r.is_pointer_button_down_on() || r.dragged();
        if r.hovered() || down {
            ctx.set_cursor_icon(if down { CursorIcon::Grabbing } else { CursorIcon::Grab });
        }
        *held = down.then_some(hold);
    } else {
        *held = None;
    }
    let taken = held.map(|h| h.chain);
    for (i, c) in made.player.chains_mut().iter_mut().enumerate() {
        let to = match (taken, *held, ray) {
            (Some(t), Some(h), Some((eye, dir))) if t == i => Some((h.bone, eye + dir * h.depth)),
            _ => None,
        };
        c.grab(to);
    }
    let near = f32::from(at.is_some() && still < LOOKED_AT);
    let a = &mut made.player.ctx.attention;
    *a += (near - *a) * (1.0 - (-dt * 5.0).exp());
    if let Some((eye, dir)) = ray.filter(|(_, d)| d.z < -1e-3) {
        let to = (eye + dir * ((3.0 * u - eye.z) / dir.z).max(0.2)) / u;
        let p = &mut made.player.ctx.pointer;
        *p = p.lerp(to, 1.0 - (-dt * 14.0).exp());
    }
}
