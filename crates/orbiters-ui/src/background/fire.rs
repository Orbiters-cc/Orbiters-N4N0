//! The New Year's fireworks over a background (`orbiters-fireworks`), whichever the person has: they come over it and light it, they
//! never take its place.
//!
//! Over a background as it is, a picture of the person's own or Orbiters' glow, they are laid onto the window as a layer of their own
//! ([`paint_fire`]). Under a finish (rain on the glass, pixels, characters) they are drawn into the picture the finish is made of
//! ([`super::Laid::fire`]), so that they come out in the same pixels and characters.
//!
//! Behind words that lie right on the background (the side menu's, the list of Settings, a page's heading) there is as good as nothing of them ([`words_at`]):
//! those stand out as they do on any other day.
//!
//! [`Night`] is when they rise: which one, how far it is, how it comes and goes. It asks for frames only while the background may move.

use crate::tries::Tries;
use super::{Backdrop, BackgroundResources, Motion, Scene};
use crate::{anim, look, theme};
use egui::{Color32, Id, Painter, Rect};
use egui_wgpu::wgpu;
use orbiters_fireworks::{vivid, Engine, Eye, Moment, Onto, Ready, Show, Targets, Variant, WINDOW_EYE};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

/// Pictures a second: over a background as it is, while a game runs beside the window, and under a finish of pixels or characters.
const FPS: f64 = 60.0;
const FPS_PLAYING: f64 = 30.0;
const FPS_FINISHED: f64 = 24.0;
/// Where the show is when it comes: right before the fans that open a passage, so that something happens at once.
const BEGINS: f64 = 35.0;
/// Another beginning, for pictures of a moment of it (`--screenshot`).
static BEGIN_AT: OnceLock<f64> = OnceLock::new();
pub fn begin_at(seconds: f64) {
    let _ = BEGIN_AT.set(seconds);
}
/// After so many seconds, a moment of its calm, it is taken back by [`BACK`], a whole number of its rounds: so that its clock stays fine
/// enough to move smoothly however long the window is open.
const FAR: f64 = BACK + 35.6;
const BACK: f64 = 36.0 * 198.0;
/// It comes and goes in so many seconds.
const COMES: f64 = 1.4;
/// Pixels it is drawn in at most.
const MOST_PIXELS: f32 = 3.8e6;

/// A moment of one of them, over one background.
#[derive(Clone, Copy, Debug)]
pub struct Fire {
    pub variant: &'static Variant,
    pub seed: u32,
    /// Seconds since it began.
    pub t: f32,
    /// How much of it there is, 0 to 1; at 0 nothing is drawn.
    pub share: f32,
    /// The colours of what it is laid over: the theme's own, then two of the background's.
    pub colors: [Color32; 3],
    /// How bright that is, 0 to 1.
    pub bright: f32,
    /// How high the page is, in points.
    pub high: f32,
}

impl PartialEq for Fire {
    fn eq(&self, o: &Self) -> bool {
        std::ptr::eq(self.variant, o.variant) && (self.seed, self.t, self.share, self.colors, self.bright, self.high) == (o.seed, o.t, o.share, o.colors, o.bright, o.high)
    }
}

impl Fire {
    fn moment(&self, how: Drawn) -> Moment {
        let linear = |c: Color32| vivid([c.r(), c.g(), c.b()].map(|v| f32::from(v) / 255.0));
        Moment {
            day: self.bright,
            high: self.high,
            share: self.share,
            // (Under a finish the page's own wash is laid over it later, `composite.wgsl`.)
            wash: if how == Drawn::Over { 0.5 } else { 0.0 },
            calm: if how == Drawn::Over { 0.3 } else { 0.0 },
            coarse: if how == Drawn::Cells { 0.85 } else { 0.0 },
            tones: self.colors.map(linear),
            ..Moment::plain(self.t, self.seed, WINDOW_EYE)
        }
    }

    /// The same picture as the other: nothing need be drawn again.
    pub(super) fn looks_as(&self, o: &Self) -> bool {
        (self.share <= 0.0 && o.share <= 0.0) || self == o
    }
}

/// Where fireworks are drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Drawn {
    /// Onto the window, over its background.
    Over,
    /// Into a background's picture, behind a pane with rain on it.
    Behind,
    /// Into one that becomes big pixels or characters.
    Cells,
}

/// The colours of `backdrop` fireworks go with, in the theme of now: its own, and where those are one colour in lighter and darker, that
/// one's neighbours, so that a night is not all green.
pub fn colors_of(backdrop: &Backdrop) -> [Color32; 3] {
    let accent = theme::accent();
    let own = look::Oklch::of(accent);
    let beside = |c: Color32, turn: f32| {
        let k = look::Oklch::of(c);
        let apart = (k.h - own.h + 540.0).rem_euclid(360.0) - 180.0;
        if k.c > 0.04 && apart.abs() > 25.0 { c } else { look::Oklch { l: 0.72, c: own.c.clamp(0.08, 0.17), h: own.h + turn }.color() }
    };
    let [a, b, c] = own_colors(backdrop, accent);
    [a, beside(b, 50.0), beside(c, -50.0)]
}

fn own_colors(backdrop: &Backdrop, accent: Color32) -> [Color32; 3] {
    match backdrop.scene {
        // Orbiters' glow, and a picture of the person's own, whose colours nobody has worked out.
        Scene::None => [accent, Color32::from_rgb(162, 89, 247), Color32::from_rgb(79, 137, 255)],
        Scene::Media => [accent, Color32::from_rgb(255, 120, 90), Color32::from_rgb(90, 170, 255)],
        _ => [accent, backdrop.colors[2], backdrop.colors[1]],
    }
}

/// Whether the fireworks go through what is done to `backdrop`'s picture, rather than onto the window.
pub fn goes_through(backdrop: &Backdrop) -> bool {
    // (Orbiters' glow has no picture: a finish changes nothing of it.)
    backdrop.scene != Scene::None && (backdrop.finish.changes() || backdrop.scene == Scene::RainOnGlass)
}

/// When fireworks rise over a window's background, and which.
#[derive(Default)]
pub struct Night {
    last: Option<f64>,
    /// By chance: which draw of the show it is. None: it has not begun.
    seed: Option<u32>,
    t: f64,
    share: f64,
}

impl Night {
    /// How much of it shows, 0 to 1.
    pub fn share(&self) -> f64 {
        self.share
    }

    /// `show` over `backdrop`, if it goes on now; `wished`: it may. To call once a frame before the background is painted. A background that
    /// stands still has none: a burst that stands still is no firework.
    pub fn step(&mut self, ctx: &egui::Context, show: Option<&'static Variant>, wished: bool, motion: Motion, backdrop: &Backdrop, bright: f32) -> Option<Fire> {
        let now = anim::time(ctx);
        let dt = self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.1));
        let Some(variant) = show.filter(|_| !motion.still() && (wished || self.share > 0.0)) else {
            *self = Self::default();
            return None;
        };
        self.last = Some(now);
        let moves = wished && motion.moves();
        // Away from the person's eyes it stops at once.
        if !motion.focused || (motion.playing && !motion.while_playing) {
            self.share = 0.0;
        }
        let seed = *self.seed.get_or_insert_with(|| {
            self.t = BEGIN_AT.get().copied().unwrap_or(BEGINS);
            // (A picture of a moment is the same each time.)
            if BEGIN_AT.get().is_some() {
                return 77;
            }
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos() / 101).wrapping_mul(2_654_435_761)
        });
        if self.t >= FAR {
            self.t -= BACK;
        }
        let window = ctx.content_rect();
        let goal = if moves { 1.0 } else { 0.0 };
        self.share = (self.share + (goal - self.share).clamp(-dt / COMES, dt / COMES)).clamp(0.0, 1.0);
        let runs = self.share > 0.0 || goal > 0.0;
        if runs {
            self.t += dt;
            let fps = if goes_through(backdrop) { FPS_FINISHED } else if motion.playing { FPS_PLAYING } else { FPS };
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.0 / fps));
        }
        Some(Fire { variant, seed, t: self.t as f32, share: anim::ease::out_cubic(self.share as f32), colors: colors_of(backdrop), bright, high: window.height().max(1.0) })
    }
}

/// Lays `fire` over whatever `rect` shows (the window's background, whole), lighting it. Nothing when there is none.
pub fn paint_fire(painter: &Painter, id: Id, rect: Rect, fire: &Fire) {
    if fire.share <= 0.0 || rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let ctx = painter.ctx();
    let pass = ctx.cumulative_pass_nr();
    let ppp = ctx.pixels_per_point();
    let full = rect.size() * ppp;
    let k = (MOST_PIXELS / (full.x * full.y).max(1.0)).sqrt().min(1.0);
    let size = [full.x, full.y].map(|v| ((v * k).round() as u32).max(8));
    painter.add(egui_wgpu::Callback::new_paint_callback(rect, OverCallback { id, fire: *fire, size, rect, pass, ctx: ctx.clone() }));
}

/// The engine's kinds of target: the window's, a copy of it to be blurred, and a background's own picture.
const WINDOW: usize = 0;
const COPY: usize = 1;
const PICTURE: usize = 2;

type Slot<T> = Arc<OnceLock<Option<T>>>;

/// What the fireworks keep on the graphics card, while there are any.
pub(super) struct Fires {
    tries: Tries,
    engine: Slot<Engine>,
    /// By where the variant is in memory: they are there for as long as the program is.
    shows: HashMap<usize, Slot<Show>>,
    /// Those of which a picture was drawn, and those the graphics card refused.
    verified: HashSet<usize>,
    refused: HashSet<usize>,
    over: Option<Over>,
}

/// The layer on the window.
struct Over {
    id: Id,
    targets: Targets,
    size: [u32; 2],
    drawn: Option<(Fire, Ready)>,
    pass: u64,
}

/// What is drawn of a background's picture before its finish, with its own targets.
#[derive(Default)]
pub(super) struct Within {
    targets: Targets,
}

fn key(v: &'static Variant) -> usize {
    std::ptr::from_ref(v) as usize
}

impl Fires {
    pub(super) fn new(tries: Tries) -> Self {
        Self { tries, engine: Slot::default(), shows: HashMap::new(), verified: HashSet::new(), refused: HashSet::new(), over: None }
    }

    /// The programs of `fire`, once they are there: made on a thread of their own, `woken` when they come.
    fn show(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, window: Onto, at_once: bool, variant: &'static Variant, ctx: &egui::Context) -> Option<(Slot<Engine>, Slot<Show>)> {
        let k = key(variant);
        if self.refused.contains(&k) {
            return None;
        }
        let engine = self.engine.clone();
        let tries = &self.tries;
        let slot = self.shows.entry(k).or_insert_with(|| {
            let slot: Slot<Show> = Slot::default();
            let (d, q, to, engine, ctx, tries) = (device.clone(), queue.clone(), slot.clone(), engine.clone(), ctx.clone(), tries.clone());
            let make = move || {
                let onto = [window, (crate::blur::OFFSCREEN, 1), (wgpu::TextureFormat::Rgba8Unorm, 1)];
                if engine.get().is_none() {
                    let _ = engine.set(Some(crate::tries::make(&d, || Engine::new(&d, &q, &onto))?));
                }
                let Some(Some(e)) = engine.get() else { return Ok(crate::tries::done()) };
                let show = crate::tries::make(&d, || e.make(variant)).inspect_err(|_| e.forget())?;
                let _ = to.set(show.map_err(|e| refuse(&e)).ok());
                Ok(crate::tries::done())
            };
            let work = move || {
                if let Err(refusal) = make() {
                    tries.put_off("fireworks", refusal, make); // i18n: not shown (the log)
                }
                ctx.request_repaint();
            };
            if at_once {
                work();
            } else {
                // No thread to be had: no fireworks, the background as it is.
                let _ = std::thread::Builder::new().name("fireworks".into()).spawn(work); // i18n: not shown (a thread's name)
            }
            slot
        });
        slot.get()?.as_ref()?;
        Some((engine, slot.clone()))
    }

    /// Gives the window's layer back when it was not painted since `pass`.
    pub(super) fn forget(&mut self, pass: u64) -> bool {
        self.over.take_if(|o| o.pass < pass).is_some()
    }

    pub(super) fn stamp(&self, id: Id) -> Option<(u32, u32, u32)> {
        let (fire, _) = self.over.as_ref().filter(|o| o.id == id)?.drawn.as_ref()?;
        Some((fire.seed, fire.t.to_bits(), fire.share.to_bits()))
    }

    /// What lays the layer `id` onto a copy of the window.
    pub(super) fn again(&self, id: Id) -> Option<Again> {
        let o = self.over.as_ref().filter(|o| o.id == id)?;
        let (fire, ready) = o.drawn.as_ref()?;
        Some(Again { engine: self.engine.clone(), show: self.shows.get(&key(fire.variant))?.clone(), ready: ready.clone() })
    }
}

/// A refusal goes to a developer's console: the background shows without fireworks.
fn refuse(error: &str) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stderr(), "fireworks left out: {error}"); // i18n: not shown (a developer's console)
}

pub(crate) struct Again {
    engine: Slot<Engine>,
    show: Slot<Show>,
    ready: Ready,
}

impl Again {
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'static>) {
        if let (Some(Some(engine)), Some(Some(show))) = (self.engine.get(), self.show.get()) {
            engine.lay(pass, show, &self.ready, COPY, 0);
        }
    }
}

/// Works `fire` out for a target of `size`; the first picture of each is watched: one the graphics card refuses is never submitted.
#[allow(clippy::too_many_arguments)]
fn work_out(fires: &mut (HashSet<usize>, HashSet<usize>), device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, engine: &Engine, show: &Show, targets: &mut Targets, fire: &Fire, how: Drawn, size: [u32; 2]) -> Option<(Ready, Option<wgpu::CommandBuffer>)> {
    let draw = |enc: &mut wgpu::CommandEncoder, targets: &mut Targets| engine.prepare(enc, show, targets, &fire.moment(how), &[], 0, None, &[Eye::window(size)], size);
    let k = key(fire.variant);
    if fires.0.contains(&k) {
        return draw(encoder, targets).map(|r| (r, None));
    }
    let mut own = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("orbiters fireworks") }); // i18n: not shown (names a graphics debugger shows)
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let ready = draw(&mut own, targets);
    let commands = own.finish();
    let failed = [crate::offscreen::block_on(internal.pop()), crate::offscreen::block_on(validation.pop())].into_iter().flatten().next();
    if let Some(e) = failed {
        refuse(&e.to_string());
        fires.1.insert(k);
        return None;
    }
    fires.0.insert(k);
    ready.map(|r| (r, Some(commands)))
}

/// What a background's picture needs to have fireworks drawn into it.
pub(super) struct Sky<'a> {
    pub(super) res: &'a mut Fires,
    pub(super) window: Onto,
    pub(super) at_once: bool,
    pub(super) ctx: &'a egui::Context,
    /// Command buffers to submit before the window's own.
    pub(super) first: &'a mut Vec<wgpu::CommandBuffer>,
}

impl Sky<'_> {
    /// `fire` worked out for a picture of `size`; what lays it there, when it can be drawn.
    pub(super) fn ready(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, within: &mut Within, fire: &Fire, how: Drawn, size: [u32; 2]) -> Option<Lays> {
        let (engine, show) = self.res.show(device, queue, self.window, self.at_once, fire.variant, self.ctx)?;
        let mut seen = (std::mem::take(&mut self.res.verified), std::mem::take(&mut self.res.refused));
        let done = work_out(&mut seen, device, encoder, engine.get()?.as_ref()?, show.get()?.as_ref()?, &mut within.targets, fire, how, size);
        (self.res.verified, self.res.refused) = seen;
        let (ready, commands) = done?;
        self.first.extend(commands);
        Some(Lays(Again { engine, show, ready }))
    }
}

pub(super) struct Lays(Again);

impl Lays {
    /// Onto the background's own picture.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass) {
        if let (Some(Some(engine)), Some(Some(show))) = (self.0.engine.get(), self.0.show.get()) {
            engine.lay(pass, show, &self.0.ready, PICTURE, 0);
        }
    }
}

struct OverCallback {
    id: Id,
    fire: Fire,
    size: [u32; 2],
    rect: Rect,
    pass: u64,
    ctx: egui::Context,
}

impl egui_wgpu::CallbackTrait for OverCallback {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, _: &egui_wgpu::ScreenDescriptor, encoder: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = resources.get_mut::<BackgroundResources>() else { return Vec::new() };
        let window = (res.onto.format, res.onto.samples);
        let at_once = res.pipelines.at_once;
        let Some((engine, show)) = res.fires.show(device, queue, window, at_once, self.fire.variant, &self.ctx) else { return Vec::new() };
        let (Some(Some(engine)), Some(Some(show))) = (engine.get(), show.get()) else { return Vec::new() };
        let mut over = res.fires.over.take().filter(|o| o.id == self.id && o.size == self.size).unwrap_or_else(|| Over { id: self.id, targets: Targets::default(), size: self.size, drawn: None, pass: 0 });
        over.pass = self.pass;
        let mut first = Vec::new();
        if over.drawn.as_ref().is_none_or(|(f, _)| *f != self.fire) {
            let mut seen = (std::mem::take(&mut res.fires.verified), std::mem::take(&mut res.fires.refused));
            let done = work_out(&mut seen, device, encoder, engine, show, &mut over.targets, &self.fire, Drawn::Over, self.size);
            (res.fires.verified, res.fires.refused) = seen;
            let Some((ready, commands)) = done else { return Vec::new() };
            over.drawn = Some((self.fire, ready));
            first.extend(commands);
        }
        res.fires.over = Some(over);
        res.painted(super::What::Fire(self.id), self.rect, self.pass);
        first
    }

    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(res) = resources.get::<BackgroundResources>() else { return };
        let Some((fire, ready)) = res.fires.over.as_ref().filter(|o| o.id == self.id && o.pass == self.pass).and_then(|o| o.drawn.as_ref()) else { return };
        let Some(show) = res.fires.shows.get(&key(fire.variant)) else { return };
        if let (Some(Some(engine)), Some(Some(show))) = (res.fires.engine.get(), show.get()) {
            engine.lay(pass, show, ready, WINDOW, 0);
        }
    }
}

/// How bright what lies behind the page is, 0 to 1, from the brightest the page's words lie on.
pub fn brightness(ground: Color32) -> f32 {
    ((look::luminance(ground) - 0.05) / 0.35).clamp(0.0, 1.0)
}
