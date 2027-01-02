//! The character in the window: made beside the interface (its meshes and pictures on a worker), drawn with the window's own
//! graphics device behind what the page paints after it, lit by the window's background as it is drawn, and touched with the
//! pointer. It never turns.
//!
//! It is drawn only by a page that asks ([`View::show`]), on every one of the screen's pictures or every second or third of them,
//! whichever is nearest above [`RATE`] a second, and at half of that where the window is not in use or runs on a battery
//! ([`pace`], [`turn`]). A frame between two of those shows the picture there is.

use super::beside::{self, Beside};
use crate::gpu::Handles;
use crate::screen_rate::Beat;
use eframe::egui_wgpu::wgpu;
use egui::{pos2, vec2, Context, CursorIcon, Id, Rect, Sense, TextureId, Ui};
use orbiters_buddy::draw::{daylight, lit};
use orbiters_buddy::moves;
use orbiters_character::acts::{Act, ACTS};
use orbiters_character::extras::{Extras, Ready};
use orbiters_character::format::Character;
use orbiters_character::glam::{Vec2, Vec3};
use orbiters_character::light::{Light, Surroundings};
use orbiters_character::notice::{Face, Notice};
use orbiters_character::measure::Missing;
use orbiters_character::parts::Looks;
use orbiters_character::player::Player;
use orbiters_character::swings::{Still, Swing};
use orbiters_character::rig::Part;
use orbiters_character::stage::bend::{Bendable, Bent};
use orbiters_character::stage::{Area, Clothes, Pipes, Shot, Sight, Stage};
use orbiters_character::touch::Hit;
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use orbiters_ui::{anim, surroundings};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Pictures a second it has at least where the screen shows as many; where the screen's rate is not known, at most.
const RATE: f64 = 60.0;
/// Seconds its first picture waits for the light.
const WAITS_FOR: f64 = 1.0;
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
    /// The screen is locked or off ([`crate::screen_unseen`]): nothing of it is drawn, and it goes on from there afterwards.
    pub unseen: bool,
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

/// Every frame is kept (the screenshot review, a test): what a worker makes is made before the next line.
pub fn is_at_once(ctx: &Context) -> bool {
    told(ctx).is_some_and(|w| orbiters_ui::glass::is_at_once(&w.gpu.textures))
}

/// The computer runs on its battery.
pub fn is_sparing(ctx: &Context) -> bool {
    told(ctx).is_some_and(|w| w.sparing)
}

/// Pictures a second wanted; none: what is there stays.
fn pace(w: &Window, focused: bool, used: bool) -> Option<f64> {
    if w.still || w.paused {
        None
    } else if !focused || w.sparing || !used {
        Some(RATE / 2.0)
    } else {
        Some(RATE)
    }
}

/// How many of the screen's pictures one of its own is there for: always the same number, so that it moves evenly, and never so
/// many that it has fewer than wanted. (59.94 and 119.88 are 60 and 120.)
fn each(rate: f64, beat: Beat) -> f64 {
    (1.0 / (beat.period * rate) + 0.02).floor().max(1.0)
}

/// How long before one of the screen's pictures a frame begins that is too late for it and counts to the next, of the time between
/// two: a frame that waited for the screen can begin a little before the moment the screen's clock says.
const EARLY: f64 = 0.1;

/// Whether another picture is due `now` when the last one was drawn at `last`: how far it moves on, and when the new one counts as
/// drawn. A frame falls a little early or late of the screen's beat; what is shown does not, so it always moves on by whole beats.
fn turn(last: f64, now: f64, rate: f64, beat: Option<Beat>) -> Option<(f64, f64)> {
    let since = now - last;
    let Some(b) = beat.filter(|_| (0.0..=0.1).contains(&since)) else {
        // (A frame that comes a little early is that one.)
        return (since >= 0.75 / rate || since < 0.0).then(|| (if since.is_finite() { since.clamp(0.0, 0.1) } else { 0.0 }, now));
    };
    let (beats, drawn) = match b.shown {
        // Every frame between two of the screen's pictures is for the second of them: one that something else on the page asked for
        // is not taken for the next.
        Some(shown) => {
            let between = |t: f64| (t - shown) / b.period + EARLY;
            let at = between(now).floor();
            (at - between(last).round(), shown + (at - EARLY) * b.period)
        }
        None => {
            let beats = (since / b.period + 0.25).floor();
            (beats, last + beats * b.period)
        }
    };
    (beats >= each(rate, b)).then_some((beats * b.period, drawn))
}

/// When the frame of the next picture begins: right after one of the screen's own, with nearly all of the time to the next before it.
fn wakes(last: f64, rate: f64, beat: Option<Beat>) -> f64 {
    let Some(b) = beat else { return last + 1.0 / rate };
    let at = last + each(rate, b) * b.period;
    match b.shown {
        Some(shown) => {
            let first = shown + 0.05 * b.period;
            first + ((at - first) / b.period).round() * b.period
        }
        None => at,
    }
}

/// On the graphics card.
struct Made {
    /// Which avatar's it is ([`View::names`]), whether it has all of its pictures, and which of the person's choices it plays.
    of: Option<String>,
    whole: bool,
    /// It is as another version of this program read it ([`View::set_old`]): it stands there and moves, and that is all.
    old: bool,
    choice: u32,
    stage: Stage,
    player: Player,
    /// Its picture as egui knows it, and which one that is.
    shown: Option<(TextureId, wgpu::Texture)>,
    /// Where on the page (pixels) that lies.
    at: Option<Area>,
    drawn: Option<(Shot, Light)>,
    /// What had come by then of what the graphics card had refused ([`Pipes::came`]).
    came: usize,
    /// Where the page it is drawn on begins in the window.
    origin: egui::Pos2,
    when: f64,
    /// It stood still for a while: posed once.
    posed: bool,
    /// What of it hangs still.
    still: Still,
}

/// On its way: what the worker says, and how to stop it.
struct Making {
    of: Option<String>,
    made: Arc<Mutex<Option<(Stage, Player)>>>,
    /// Whether it can stand there, once that is known.
    said: Arc<OnceLock<Result<(), Missing>>>,
    stop: Arc<AtomicBool>,
    /// The animation it is made with, and which of the person's choices ([`View::choice`]).
    act: &'static Act,
    choice: u32,
}

/// The whole pictures of the one that stands there, on their way.
struct Dressing {
    made: Arc<Mutex<Option<Clothes>>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Dressing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What an animation needs before it can play, on its way on a worker; the one before goes on until then.
struct Coming {
    act: &'static Act,
    choice: u32,
    ready: Arc<OnceLock<Ready>>,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the gallery's pictures are drawn with: the character on Home once more, sharing what it is made of.
pub struct Twin {
    pub stage: Stage,
    pub player: Player,
    pub pipes: Arc<Pipes>,
    pub light: Light,
    pub gpu: Handles,
    pub extras: Extras,
}

/// All a character is on the graphics card, given away ([`View::give_up`]).
pub struct Parts {
    pub stage: Stage,
    pub player: Player,
    pub pipes: Arc<Pipes>,
    pub light: Light,
    pub gpu: Handles,
    pub extras: Extras,
    /// A picture of it may be kept as the avatar's.
    pub is_it: bool,
}

/// An avatar as it is on the graphics card, but for the picture it is drawn in: taken off, or made before it is wanted. It stands on the
/// page from one frame to the next ([`View::put_on`]).
pub struct Body {
    pub of: String,
    stage: Stage,
    player: Player,
    pipes: Arc<Pipes>,
    gpu: Handles,
    /// The animation it was made with, and which of the person's choices.
    act: &'static Act,
    choice: u32,
    /// What of it hangs still.
    still: Still,
}

impl Body {
    /// How much of the graphics card it holds.
    pub fn bytes(&self) -> u64 {
        self.stage.bytes()
    }
}

/// Makes a body on a worker, as it would be made for the page now.
pub struct Maker {
    pipes: Arc<Pipes>,
    gpu: Handles,
    act: &'static Act,
    choice: u32,
    extras: Extras,
}

impl Maker {
    /// None: told to stop, or it cannot stand (which is found and said once it is wanted).
    pub fn body(self, of: String, c: &Character, stop: &AtomicBool) -> Option<Body> {
        let Self { pipes, gpu, act, choice, extras } = self;
        let (stage, mut player) = Stage::new(&gpu.device, &gpu.queue, pipes.clone(), c, &|| stop.load(Ordering::Relaxed)).ok()??;
        pipes.ready_for(&gpu.device, act);
        player.play_ready(act, Ready::new(act, &extras));
        Some(Body { of, stage, player, pipes, gpu, act, choice, still: Still::new() })
    }
}

/// The character of one window.
pub struct View {
    /// Which avatar's the next one given is, and the ones that were taken off for another.
    name: Option<String>,
    off: Vec<Body>,
    /// What the avatar is made of, until it is on the graphics card: it is large.
    character: Option<Arc<Character>>,
    act: &'static Act,
    /// Another animation was asked for, and does not play yet.
    again: bool,
    /// Where in it that one begins.
    from: f32,
    coming: Option<Coming>,
    /// What the person chose for the animations, and how often that changed.
    extras: Extras,
    choice: u32,
    made: Option<Made>,
    /// How many were made so far.
    came: u32,
    /// The one that stands there, or is made, has small pictures for now; the whole one, once it is read; and its pictures, on
    /// their way to the graphics card.
    quick: bool,
    /// The one given last is an old one ([`View::set_old`]).
    old: bool,
    whole: Option<Arc<Character>>,
    clothes: Option<Dressing>,
    making: Option<Making>,
    pipes: Option<Arc<Pipes>>,
    gpu: Option<Handles>,
    /// It stood there since this avatar came: a page keeps its place while it is made again.
    stood: bool,
    light: Option<Light>,
    waits: Option<f64>,
    /// Where the person has a hand on it.
    held: Option<Hit>,
    pointer: Option<(egui::Pos2, f32)>,
    /// The mouse near its face.
    notice: Notice,
    /// What it does on the page round it.
    beside: Beside,
    /// The avatar's meshes that are switched off, and the one pointed at.
    looks: Looks,
    pointed: Option<usize>,
    /// It is told what to do, on its way out of the page or back.
    told: Option<Told>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            name: None,
            off: vec![],
            character: None,
            act: &ACTS[0],
            again: false,
            from: 0.0,
            coming: None,
            extras: Extras::default(),
            choice: 0,
            made: None,
            came: 0,
            quick: false,
            old: false,
            whole: None,
            clothes: None,
            making: None,
            pipes: None,
            gpu: None,
            stood: false,
            light: None,
            waits: None,
            held: None,
            pointer: None,
            notice: Notice::default(),
            beside: Beside::default(),
            looks: Looks::default(),
            pointed: None,
            told: None,
        }
    }
}

impl View {
    /// Another avatar, or none. Its pictures and buffers are made on a worker; the one before stays until the new one is ready.
    pub fn set_character(&mut self, ctx: &Context, c: Option<Arc<Character>>) {
        (self.making, self.quick, self.old, self.whole, self.clothes) = (None, false, false, None, None);
        self.character = c;
        if self.character.is_none() {
            self.stood = false;
            self.sleep();
        } else {
            self.make(ctx);
        }
    }

    /// Which avatar's the next one given is: one taken off for another is kept for whoever asks ([`View::taken_off`]).
    pub fn names(&mut self, avatar: &str) {
        self.name = Some(avatar.into());
    }

    /// The avatar on the page, with all of its pictures, and no old one.
    pub fn wears(&self) -> Option<&str> {
        self.made.as_ref().filter(|m| m.whole && !m.old)?.of.as_deref()
    }

    /// The one on the page stays: another was on its way, and is not wanted any more.
    pub fn keeps(&mut self) {
        (self.making, self.quick, self.whole, self.clothes, self.character) = (None, false, None, None, None);
        self.name = self.made.as_ref().and_then(|m| m.of.clone());
        self.stood = self.made.is_some();
    }

    /// Those that were taken off since this was asked last.
    pub fn taken_off(&mut self) -> Vec<Body> {
        std::mem::take(&mut self.off)
    }

    /// What makes another one ready beside the one on the page.
    pub fn maker(&mut self, ctx: &Context) -> Option<Maker> {
        let w = told(ctx)?;
        let pipes = self.pipes.get_or_insert_with(|| Arc::new(Pipes::new(&w.gpu.device))).clone();
        Some(Maker { pipes, gpu: w.gpu.clone(), act: self.act, choice: self.choice, extras: self.extras.clone() })
    }

    /// This one stands there from the next frame on, in the place and at the moment of the one before it.
    pub fn put_on(&mut self, b: Body) {
        let time = self.made.as_ref().filter(|_| !self.again).map(|m| m.player.time);
        self.keeps();
        let shown = self.put_by();
        let Body { of, stage, mut player, pipes, gpu, act, choice, still } = b;
        let other = act.id != self.act.id || choice != self.choice;
        match time {
            Some(t) if other => self.from = t,
            Some(t) => player.seek(t),
            None => {}
        }
        self.name = Some(of.clone());
        self.made = Some(Made { of: Some(of), whole: true, old: false, choice, stage, player, shown, at: None, drawn: None, came: 0, origin: egui::Pos2::ZERO, when: f64::NEG_INFINITY, posed: false, still });
        (self.pipes, self.gpu) = (Some(pipes), Some(gpu));
        (self.stood, self.again, self.held) = (true, self.again || other, None);
        self.came = self.came.wrapping_add(1);
    }

    /// The one on the page is taken off, and kept if it is whole, no old one and somebody's; its picture's place is given back.
    fn put_by(&mut self) -> Option<(TextureId, wgpu::Texture)> {
        let m = self.made.take()?;
        if let (Some(of), Some(pipes), Some(gpu), true) = (m.of, self.pipes.clone(), self.gpu.clone(), m.whole && !m.old) {
            let mut stage = m.stage;
            stage.rests();
            let act = m.player.act();
            self.off.push(Body { of, stage, player: m.player, pipes, gpu, act, choice: m.choice, still: m.still });
        }
        m.shown
    }

    /// Nothing stands there any more; the one that did is kept as [`View::taken_off`].
    pub fn take_off(&mut self) {
        self.keeps();
        self.clear();
        self.stood = false;
        // (The page's light is the same for the next one.)
        let light = self.light;
        self.sleep();
        self.light = light;
    }

    fn clear(&mut self) {
        if let (Some((id, _)), Some(gpu)) = (self.put_by(), &self.gpu) {
            gpu.textures.write().free_texture(&id);
        }
    }

    /// The same with small pictures, until the whole one is there ([`View::complete`]).
    pub fn set_quick(&mut self, ctx: &Context, c: Arc<Character>) {
        self.set_character(ctx, Some(c));
        self.quick = true;
    }

    /// The same as another version of this program read it, until it is read again and [`View::complete`] puts that in its place. Until
    /// then it is not taken for the avatar: it is not kept at hand, and no picture of it is.
    pub fn set_old(&mut self, ctx: &Context, c: Arc<Character>) {
        self.set_character(ctx, Some(c));
        self.old = true;
    }

    /// The one given to [`View::set_quick`], with all of its pictures: it stands and moves on as it does, and wears these as soon as
    /// the graphics card has them.
    pub fn complete(&mut self, ctx: &Context, c: Arc<Character>) {
        if self.quick && (self.made.is_some() || self.making.is_some()) {
            self.whole = Some(c);
            ctx.request_repaint();
        } else {
            self.set_character(ctx, Some(c));
        }
    }

    /// Its pictures are not the whole ones yet.
    pub fn is_quick(&self) -> bool {
        self.quick
    }

    /// The whole pictures: they are sent once the quick ones stand there, and worn once they are all sent.
    fn dress(&mut self, ctx: &Context) {
        let Some(made) = self.made.as_mut().filter(|_| self.quick && self.making.is_none()) else { return };
        if let Some(clothes) = self.clothes.as_ref().and_then(|c| c.made.locked().take()) {
            made.stage.wear(clothes);
            (made.whole, made.drawn) = (true, None);
            (self.quick, self.clothes) = (false, None);
            return;
        }
        let (Some(w), Some(pipes)) = (told(ctx), self.pipes.clone()) else { return };
        let Some(c) = self.whole.take() else { return };
        let coming = Dressing { made: Arc::default(), stop: Arc::default() };
        let (made, stop, ctx) = (coming.made.clone(), coming.stop.clone(), ctx.clone());
        let at_once = orbiters_ui::glass::is_at_once(&w.gpu.textures);
        let send = move || {
            *made.locked() = Clothes::new(&w.gpu.device, &w.gpu.queue, &pipes, &c, &|| stop.load(Ordering::Relaxed));
            ctx.request_repaint();
        };
        // (Where every frame is kept, a picture never depends on when a thread is done.)
        if at_once {
            send();
        } else {
            orbiters_core::threads::start("home-character-clothes", send);
        }
        self.clothes = Some(coming);
    }

    /// Plays an animation's intro from the start, then its idle ([`orbiters_character::ANIMATIONS`]).
    pub fn play(&mut self, id: &str) {
        self.play_from(id, 0.0);
    }

    /// The same from a moment of it ([`Player::seek`]).
    pub fn play_from(&mut self, id: &str, from: f32) {
        if let Some(act) = orbiters_character::acts::act(id) {
            (self.act, self.again, self.from) = (act, true, from);
        }
    }

    /// Meshes of the avatar that are not shown, and what of it hangs still.
    pub fn set_looks(&mut self, looks: Looks) {
        self.looks = looks;
    }

    #[cfg(test)]
    pub fn looks(&self) -> &Looks {
        &self.looks
    }

    /// What of it swings by itself, and how many of each.
    pub fn swings(&self) -> Vec<(Swing, usize)> {
        let all = || self.made.iter().flat_map(|m| m.player.chains()).map(|c| c.kind);
        Swing::ALL.into_iter().map(|k| (k, all().filter(|x| *x == k).count())).filter(|k| k.1 > 0).collect()
    }

    /// Where its face is seen in the window, the middle between its eyes, and half its width (the screenshot review's mouse goes there).
    pub fn face(&self, ctx: &Context) -> Option<(egui::Pos2, f32)> {
        let m = self.made.as_ref()?;
        let (shot, origin) = (m.drawn?.0, m.origin);
        let (at, half, _) = face_of(&m.player, &Sight::new(&m.player, &shot))?;
        let ppp = ctx.pixels_per_point();
        Some((origin + vec2(at.x, at.y) / ppp, half / ppp))
    }

    /// This mesh of it is lit.
    pub fn point_at(&mut self, mesh: Option<usize>) {
        self.pointed = mesh;
    }

    /// What it draws on the glass and who it holds, from the next time an animation is played ([`View::play`]) or an avatar comes.
    pub fn set_extras(&mut self, extras: Extras) {
        self.extras = extras;
        self.choice = self.choice.wrapping_add(1);
    }

    pub fn extras(&self) -> &Extras {
        &self.extras
    }

    /// Counted up with each [`View::set_extras`].
    pub fn choice(&self) -> u32 {
        self.choice
    }

    /// What stands there is the one given last, and that is no old one.
    fn is_it(&self) -> bool {
        self.character.is_none() && self.made.as_ref().is_some_and(|m| !m.old)
    }

    /// For pictures of it beside the one on the page; none until that stands there in its light.
    pub fn twin(&self) -> Option<Twin> {
        let (made, gpu) = (self.made.as_ref().filter(|_| self.is_it())?, self.gpu.clone()?);
        Some(Twin { stage: made.stage.again(&gpu.device), player: made.player.again(), pipes: self.pipes.clone()?, light: self.light?, gpu, extras: self.extras.clone() })
    }

    /// What the chosen animation plays with, once it is there. What takes longer than a frame is made on a worker.
    fn ready_to_play(&mut self, ctx: &Context, gpu: &Handles) -> Option<Ready> {
        if !Ready::takes_a_while(self.act) {
            self.coming = None;
            return Some(Ready::new(self.act, &self.extras));
        }
        if self.coming.as_ref().is_none_or(|c| c.act.id != self.act.id || c.choice != self.choice) {
            let ready = Arc::new(OnceLock::new());
            self.coming = Some(Coming { act: self.act, choice: self.choice, ready: ready.clone() });
            let (act, extras, pipes, device, ctx) = (self.act, self.extras.clone(), self.pipes.clone(), gpu.device.clone(), ctx.clone());
            let make = move || {
                if let Some(p) = pipes {
                    p.ready_for(&device, act);
                }
                let _ = ready.set(Ready::new(act, &extras));
                ctx.request_repaint();
            };
            if orbiters_ui::glass::is_at_once(&gpu.textures) {
                make();
            } else if std::thread::Builder::new().name("home-character-act".into()).spawn(make).is_err() {
                // It makes what it needs where it first needs it.
                self.coming = None;
                return Some(Ready::new(self.act, &self.extras));
            }
        }
        let ready = self.coming.as_ref()?.ready.get().cloned()?;
        self.coming = None;
        Some(ready)
    }

    /// It is drawn, or will be again in a moment after [`View::sleep`]: a page keeps its place.
    pub fn ready(&self) -> bool {
        match self.making.as_ref().and_then(|m| m.said.get()) {
            Some(said) => said.is_ok(),
            None => self.stood,
        }
    }

    /// Why the avatar cannot be shown, in the person's words.
    pub fn failed(&self) -> Option<&str> {
        self.making.as_ref()?.said.get()?.err().map(|m| match m {
            Missing::Hips => tr("This avatar has no hips to stand on."),
            Missing::Head => tr("This avatar has no head."),
            Missing::Arms => tr("This avatar is missing an arm."),
            Missing::Legs => tr("This avatar is missing a leg."),
            Missing::NotStanding(_) => tr("This avatar doesn't stand on its feet."),
            Missing::Mesh => tr("There is nothing to see of this avatar."),
        })
    }

    /// Nothing of an avatar is here: none was given, or it was let go of ([`View::sleep`]) and has to be given again.
    pub fn is_empty(&self) -> bool {
        self.character.is_none() && self.made.is_none() && self.making.is_none()
    }

    /// Lets go of everything (Home left, the window minimised): the avatar is given again when it is seen again.
    pub fn sleep(&mut self) {
        (self.making, self.pipes, self.light, self.waits, self.held, self.pointer) = (None, None, None, None, None, None);
        self.let_go();
        // (What it was still being made of too.)
        (self.gpu, self.coming, self.character, self.quick, self.whole, self.clothes) = (None, None, None, false, None, None);
    }

    /// Lets go of everything as [`View::sleep`] does, and gives what it was made of to who asks, for one last picture; none where
    /// it did not stand there yet.
    pub fn give_up(&mut self) -> Option<Parts> {
        let (pipes, gpu, light) = (self.pipes.clone(), self.gpu.clone(), self.light.unwrap_or_default());
        let (is_it, made) = (self.is_it(), self.made.take());
        self.sleep();
        let mut made = made?;
        let gpu = gpu?;
        if let Some((id, _)) = made.shown.take() {
            gpu.textures.write().free_texture(&id);
        }
        Some(Parts { stage: made.stage, player: made.player, pipes: pipes?, light, gpu, extras: self.extras.clone(), is_it })
    }

    /// How tall it was drawn last, pixels.
    pub fn tall(&self) -> Option<f32> {
        Some(self.made.as_ref()?.drawn?.0.tall)
    }

    /// Counted up with each avatar that came to stand there.
    pub fn came(&self) -> u32 {
        self.came
    }

    /// What makes a shape of the one that stands there for the graphics card, on a worker. None: none stands there that is to be moved;
    /// none in it: this one cannot be moved so.
    pub fn bendable(&self) -> Option<Option<(Bendable, Handles)>> {
        let made = self.made.as_ref().filter(|m| !m.old)?;
        Some(made.stage.bendable().zip(self.gpu.clone()))
    }

    /// So much of these is on it from the next picture on. `fresh`: they were not on it before. `false`: the graphics card does not do it.
    pub fn bend(&mut self, bent: &[Bent], weight: f32, fresh: bool) -> bool {
        let (Some(made), Some(gpu)) = (&mut self.made, &self.gpu) else { return false };
        if fresh {
            bent.iter().for_each(|b| made.stage.makes_room(b));
        }
        made.drawn = None;
        bent.iter().all(|b| b.to(&gpu.device, &gpu.queue, weight))
    }

    /// It may go out, and that takes a moment yet: it shows at once that it heard.
    pub fn gets_ready(&mut self) {
        self.tell(What::Waits);
    }

    /// Down in its crouch for the jump out of the page: the desktop has it from there.
    pub fn leaves(&mut self) {
        self.tell(What::Crouches);
    }

    /// It is down, and waits there. (Where nothing moves, at once.)
    pub fn is_down(&self) -> bool {
        self.made.as_ref().is_none_or(|m| m.posed) || self.told.as_ref().is_some_and(|t| t.what == What::Crouches && t.t >= moves::DOWN_AT - 0.04)
    }

    /// How long it waited before it was let go, seconds.
    pub fn waited(&self) -> f32 {
        self.told.as_ref().map_or(0.0, |t| t.waited)
    }

    /// It is back: it stands as it does out there, in the same light, until that one is gone.
    pub fn arrives(&mut self) {
        if self.told.as_ref().is_none_or(|t| t.what != What::Arrives) {
            self.told = Some(Told { what: What::Arrives, t: 0.0, waited: 0.0, most: 1.0, lit: 1.0 });
        }
    }

    /// It does as it likes on the page, from wherever it was.
    pub fn stays(&mut self) {
        if let Some(t) = &mut self.told {
            t.what = t.what.done();
        }
    }

    /// Nothing of its way out is left: it is gone.
    pub fn went(&mut self) {
        self.told = None;
    }

    fn tell(&mut self, what: What) {
        let t = self.told.get_or_insert(Told { what, t: 0.0, waited: 0.0, most: 0.0, lit: 0.0 });
        if t.what != what {
            (t.waited, t.t) = (if t.what == What::Waits { t.t } else { 0.0 }, 0.0);
            t.what = what;
        }
    }

    /// Its picture is on the page.
    pub fn is_drawn(&self) -> bool {
        self.made.as_ref().is_some_and(|m| m.shown.is_some() && m.drawn.is_some())
    }

    fn let_go(&mut self) {
        if let (Some(Made { shown: Some((id, _)), .. }), Some(gpu)) = (self.made.take(), &self.gpu) {
            gpu.textures.write().free_texture(&id);
        }
    }

    /// Has it made where nothing of it is (a page that waits for [`View::ready`] before it shows it).
    pub fn prepare(&mut self, ctx: &Context) {
        if self.made.is_none() && self.making.is_none() {
            self.make(ctx);
        }
    }

    /// One is on its way: what draws any of them is made meanwhile.
    pub fn warm(&mut self, ctx: &Context) {
        let Some(w) = told(ctx).filter(|w| self.pipes.is_none() && !orbiters_ui::glass::is_at_once(&w.gpu.textures)) else { return };
        let pipes = Arc::new(Pipes::new(&w.gpu.device));
        self.pipes = Some(pipes.clone());
        let (device, act) = (w.gpu.device.clone(), self.act);
        orbiters_core::threads::start("home-character-pipes", move || {
            let _t = orbiters_character::clock::takes("pipelines ahead"); // i18n: not shown (the log)
            pipes.ready(&device, [true; 3]);
            pipes.ready_for(&device, act);
        });
    }

    /// Has the worker make what the graphics card needs.
    fn make(&mut self, ctx: &Context) {
        let (Some(w), Some(c), None) = (told(ctx), self.character.clone(), &self.making) else { return };
        let pipes = self.pipes.get_or_insert_with(|| Arc::new(Pipes::new(&w.gpu.device))).clone();
        self.gpu = Some(w.gpu.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let making = Making { of: self.name.clone(), made: Arc::default(), said: Arc::default(), stop, act: self.act, choice: self.choice };
        let (act, extras) = (self.act, self.extras.clone());
        let (device, queue, ctx) = (w.gpu.device.clone(), w.gpu.queue.clone(), ctx.clone());
        let (made, said, stop) = (making.made.clone(), making.said.clone(), making.stop.clone());
        let make = move || {
            let began = Instant::now();
            let mut stage = Stage::new(&device, &queue, pipes.clone(), &c, &|| stop.load(Ordering::Relaxed));
            drop(c);
            if let Ok(Some((_, player))) = &mut stage {
                pipes.ready_for(&device, act);
                player.play_ready(act, Ready::new(act, &extras));
            }
            let _ = said.set(match stage {
                Ok(Some(stage)) => {
                    log_info!("home character: made in {ms} ms", ms = began.elapsed().as_millis()); // i18n: not shown (the log)
                    *made.locked() = Some(stage);
                    Ok(())
                }
                Ok(None) => return,
                Err(why) => {
                    log_info!("home character: not shown: {why}", why = why); // i18n: not shown (the log)
                    super::lies(why);
                    Err(why)
                }
            });
            ctx.request_repaint();
        };
        // (Where every frame is kept, a picture never depends on when a thread is done.)
        let made = if orbiters_ui::glass::is_at_once(&w.gpu.textures) {
            make();
            true
        } else {
            std::thread::Builder::new().name("home-character-view".into()).spawn(make).is_ok()
        };
        if made {
            self.making = Some(making);
        }
    }

    /// What the worker made.
    fn take(&mut self) {
        let Some(said) = self.making.as_ref().and_then(|m| m.said.get()) else { return };
        if said.is_err() {
            // (What was said stays, for the page.)
            self.stood = false;
            self.clear();
            return;
        }
        let Some(making) = self.making.take() else { return };
        let Some((stage, mut player)) = making.made.locked().take() else { return };
        // The same avatar saved again goes on where it was; its picture is replaced in place.
        let time = self.made.as_ref().filter(|_| !self.again).map(|m| m.player.time);
        let another = self.made.as_ref().is_some_and(|m| m.of != making.of);
        let shown = if another { self.put_by() } else { self.made.take().and_then(|m| m.shown) };
        let still = Still::new();
        // Another one was chosen while it was made: that comes next.
        let other = making.act.id != self.act.id || making.choice != self.choice;
        if let Some(t) = time.filter(|_| !other) {
            player.seek(t);
        }
        self.made = Some(Made { of: making.of.clone(), whole: !self.quick, old: self.old, choice: making.choice, stage, player, shown, at: None, drawn: None, came: 0, origin: egui::Pos2::ZERO, when: f64::NEG_INFINITY, posed: false, still });
        (self.stood, self.again, self.held, self.character) = (true, other, None, None);
        self.came = self.came.wrapping_add(1);
    }

    /// Draws the character into `page`, behind what is painted after it. Pressed, it is bumped there and has something to say about
    /// it; held, it is pulled along: only in its own lane, and everything on the page above it wins.
    pub fn show(&mut self, ui: &mut Ui, page: Rect, lane: Lane, _ground: &Ground) {
        let ctx = ui.ctx().clone();
        let Some(window) = told(&ctx) else { return };
        self.take();
        self.dress(&ctx);
        self.prepare(&ctx);
        let next = if self.again && self.made.is_some() { self.ready_to_play(&ctx, &window.gpu) } else { None };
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
        let moves = pace(&window, focused, !anim::is_resting(&ctx) || self.held.is_some());
        // Where it stands still a touch is a small thing, and as soon as that is over nothing moves again.
        let stands = window.still && !window.paused;
        let every = moves.or_else(|| (stands && made.player.touch.awake()).then_some(RATE));
        let beat = crate::screen_rate::beat(&ctx);
        // (Unseen it takes no turn, and its first one afterwards starts a new count: the time between moves nothing.)
        let step = every.filter(|_| !window.unseen).and_then(|rate| turn(made.when, now, rate, beat));
        if window.unseen {
            made.when = f64::NEG_INFINITY;
        }
        let (due, dt) = (step.is_some(), step.map_or(0.0, |s| s.0 as f32));
        if let Some(ready) = next {
            made.player.play_ready(self.act, ready);
            let arrives = self.told.as_ref().is_some_and(|t| t.what == What::Arrives);
            if arrives {
                // It is here: its animation does not bring it in.
                self.from = self.from.max(self.act.intro_len + self.act.crossfade);
            }
            if self.from > 0.0 {
                made.player.seek(std::mem::take(&mut self.from));
            }
            if arrives {
                // Its tail hangs and swings as that of the one out there does by now.
                (0..90).rev().for_each(|k| made.player.advance_with(1.0 / 60.0, |ctx| moves::at_home(ctx, moves::clock() - k as f32 / 60.0)));
            }
            (self.again, self.held, made.posed, made.choice) = (false, None, false, self.choice);
        }
        // (On its way out or back it is busy: no hand holds it up.)
        let busy = self.told.is_some();
        if busy && self.held.take().is_some() {
            made.player.let_go();
        }
        if moves.is_some() || stands {
            touch(ui, made, &shot, origin, lane, page, &mut self.held, &mut self.pointer, &mut self.notice, if due { dt } else { 0.0 }, stands, busy);
        } else if self.held.take().is_some() {
            made.player.let_go();
        }
        if moves.is_some() {
            made.posed = false;
        } else if !made.posed && (window.still || made.player.time < made.player.act().intro_len) {
            // Standing as it does after its intro, not halfway through it; what the person drew for it, or gave it, is to be seen.
            let act = made.player.act();
            made.player.seek(if self.extras.mark(act) != 0 { act.still.at } else { act.intro_len + act.crossfade });
            made.posed = true;
            made.drawn = None;
        }
        match (&mut self.light, to) {
            (Some(l), Some(to)) if moves.is_some() => {
                if due {
                    l.follow(to, dt);
                }
            }
            (l, Some(to)) => *l = Some(to),
            (Some(_), None) => {}
            // (Its first picture waits for the light it stands in, a frame or three; where that never comes, a studio's.)
            (None, None) if now - *self.waits.get_or_insert(now) < WAITS_FOR => {
                ctx.request_repaint();
                return;
            }
            (None, None) => {}
        }
        let own = self.light.unwrap_or_default();
        self.told.take_if(|t| t.is_over());
        let light = self.told.as_ref().map_or(own, |t| own.mix(lit(&daylight(), 1.0), smoothed(t.lit)));
        if made.still != self.looks.still {
            made.player.hold_still(&self.looks.still);
            // (Where nothing moves it is posed once more.)
            (made.still, made.posed, made.drawn) = (self.looks.still.clone(), false, None);
        }
        if made.stage.hidden != self.looks.hidden || made.stage.pointed != self.pointed {
            (made.stage.hidden, made.stage.pointed, made.drawn) = (self.looks.hidden.clone(), self.pointed, None);
        }
        if moves.is_some() {
            let sight = Sight::new(&made.player, &shot);
            let at = beside::Where { sight: &sight, origin, ppp, unit: made.player.rig.unit };
            self.beside.look(&ctx, &mut made.player, lane, &at, now);
        }
        let came = made.stage.pipes().came();
        if due || made.drawn != Some((shot, light)) || made.came != came {
            if let Some((_, when)) = step {
                match &mut self.told {
                    Some(t) => t.plays(&mut made.player, dt),
                    None if stands => made.player.stand(dt),
                    None => made.player.advance(dt),
                }
                made.when = when;
            }
            draw(made, &window.gpu, &light, &shot);
            (made.drawn, made.came) = (Some((shot, light)), came);
        }
        if let (Some((id, texture)), Some(at)) = (&made.shown, made.at) {
            let rect = Rect::from_min_size(origin + vec2(at.x as f32, at.y as f32) / ppp, vec2(at.width as f32, at.height as f32) / ppp);
            let uv = Rect::from_min_max(egui::Pos2::ZERO, pos2(at.width as f32 / texture.width() as f32, at.height as f32 / texture.height() as f32));
            self.beside.paint(ui, beside::Shown { id: *id, rect, uv, clip: page.intersect(ui.clip_rect()) }, &made.player.frame);
        }
        if moves.is_some() {
            let sight = Sight::new(&made.player, &shot);
            let at = beside::Where { sight: &sight, origin, ppp, unit: made.player.rig.unit };
            self.beside.hang(&ctx, &made.player.frame, &at, now);
            beside::dot(&ctx, &made.player.frame, &at);
        } else if window.still {
            self.beside.straighten(&ctx);
        }
        if let Some(rate) = every.filter(|_| !window.unseen) {
            // (From this moment: making the frame took a while already.)
            let wait = wakes(made.when, rate, beat) - crate::screen_rate::clock(&ctx);
            ctx.request_repaint_after(Duration::from_secs_f64(wait.clamp(0.0, 1.0)));
        }
    }
}

impl View {
    /// After the page: itself once more in front, where it has its hand on one of the page's cards.
    pub fn over(&mut self, ui: &Ui) {
        self.beside.over(ui);
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// What it is told to do instead of its animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// It cannot wait to go out.
    Waits,
    Crouches,
    /// It came back, and stands as it does in its own window.
    Arrives,
    /// The same once nobody tells it any more: its animation has it again by and by.
    Waited,
    Crouched,
    Arrived,
}
impl What {
    fn done(self) -> Self {
        match self {
            What::Waits => What::Waited,
            What::Crouches => What::Crouched,
            What::Arrives => What::Arrived,
            done => done,
        }
    }
}

struct Told {
    what: What,
    /// Seconds of it, and how long it waited before.
    t: f32,
    waited: f32,
    /// How much of what it does this is, 0 its animation to 1; and how much of its light is the desktop's.
    most: f32,
    lit: f32,
}
impl Told {
    fn is_over(&self) -> bool {
        self.what == self.what.done() && self.most <= 0.0 && self.lit <= 0.0
    }
    fn plays(&mut self, player: &mut Player, dt: f32) {
        let goes = self.what != self.what.done();
        self.t += dt;
        // (Down in its crouch it waits.)
        let (up, down) = if goes { (dt / 0.15, dt / 0.3) } else { (-dt / 0.6, -dt / 0.6) };
        (self.most, self.lit) = ((self.most + up).clamp(0.0, 1.0), (self.lit + down).clamp(0.0, 1.0));
        let was = player.act().frame_at(&player.ctx, player.time);
        player.advance_with(dt, |ctx| {
            let told = match self.what {
                What::Waits | What::Waited => moves::eager(ctx, self.t),
                What::Crouches | What::Crouched => moves::lets_go(ctx, self.waited, self.t),
                What::Arrives | What::Arrived => moves::at_home(ctx, moves::clock()),
            };
            was.mix(told, smoothed(self.most))
        });
    }
}

fn smoothed(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Its picture at this moment.
fn draw(made: &mut Made, gpu: &Handles, light: &Light, shot: &Shot) {
    let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("home character") }); // i18n: not shown (a debug label of the graphics driver)
    let at = made.stage.draw(&gpu.device, &gpu.queue, &mut encoder, &made.player, light, shot);
    gpu.queue.submit([encoder.finish()]);
    let pipes = made.stage.pipes();
    // (Where it could not be drawn for want of something, its last picture stays, where it was.)
    if at.is_some() || !pipes.lacks() {
        made.at = at;
    }
    if let Some(why) = pipes.why() {
        let (again, device) = (pipes.clone(), gpu.device.clone());
        orbiters_ui::tries::wait_for(&gpu.textures, "character", &why, move || again.again(&device)); // i18n: not shown (the log)
    }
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

/// The middle between its eyes, and how far apart they are, in metres.
fn between(p: &Player) -> (Vec3, f32) {
    let [l, r] = [Part::EyeL, Part::EyeR].map(|e| p.rig.part(&p.skel, e).0);
    ((l + r) * 0.5, l.distance(r))
}

/// Its face on the page, in pixels: the middle between its eyes, half its width, and how far apart they are.
fn face_of(p: &Player, sight: &Sight) -> Option<(Vec2, f32, f32)> {
    let (mid, apart) = between(p);
    let wide = p.rig.body.head_side * p.rig.unit;
    let (at, side) = (sight.at(mid)?, sight.at(mid + sight.right * wide)?);
    let half = at.distance(side);
    Some((at, half, apart / wide.max(1e-4) * half))
}

/// The pointer: the eyes may follow it, and it is a hand on the character. `small`: less motion is wanted. `busy`: it takes no hand.
#[allow(clippy::too_many_arguments)]
fn touch(ui: &mut Ui, made: &mut Made, shot: &Shot, origin: egui::Pos2, lane: Lane, page: Rect, held: &mut Option<Hit>, pointer: &mut Option<(egui::Pos2, f32)>, notice: &mut Notice, dt: f32, small: bool, busy: bool) {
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
    let sight = Sight::new(&made.player, shot);
    let on_page = |p: egui::Pos2| Vec2::new(p.x - origin.x, p.y - origin.y) * ppp;
    let ray = at.map(|p| sight.ray(on_page(p)));
    made.origin = origin;
    let between = between(&made.player).0;
    if let Some((mid, half, eyes)) = face_of(&made.player, &sight) {
        let face = Face { at: mid, eyes, half };
        notice.step(face, at.filter(|_| held.is_none()).map(on_page), still <= dt, dt);
    }
    if !busy {
        hand(ui, made, shot, origin, lane, page, held, small);
    }
    if small {
        return;
    }
    (made.player.ctx.stare, made.player.ctx.cross) = (notice.stare(), notice.cross());
    let near = f32::from(at.is_some() && (still < LOOKED_AT || held.is_some()));
    let a = &mut made.player.ctx.attention;
    *a += (near - *a) * (1.0 - (-dt * 5.0).exp());
    if let Some((eye, dir)) = ray.filter(|(_, d)| d.z < -1e-3) {
        let to = (eye + dir * ((3.0 * u - eye.z) / dir.z).max(0.2)) / u;
        let p = &mut made.player.ctx.pointer;
        *p = p.lerp(to, 1.0 - (-dt * 14.0).exp());
        // The same place a hand's breadth before the face: from there it is far to a side.
        let to = (eye + dir * ((between.z + 0.55 * u - eye.z) / dir.z).max(0.2)) / u;
        let near = &mut made.player.ctx.near;
        *near = near.lerp(to, 1.0 - (-dt * 16.0).exp());
    }
}

/// The hand of the person on it: a press bumps it where it lands, and from there it may be pulled. Its lane alone: what lies beside it
/// on the page is the page's, and what the page draws over it is pressed first.
#[allow(clippy::too_many_arguments)]
fn hand(ui: &mut Ui, made: &mut Made, shot: &Shot, origin: egui::Pos2, lane: Lane, page: Rect, held: &mut Option<Hit>, small: bool) {
    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let Some(seen) = made.at else { return };
    let seen = Rect::from_min_size(origin + vec2(seen.x as f32, seen.y as f32) / ppp, vec2(seen.width as f32, seen.height as f32) / ppp);
    let there = seen.intersect(page).intersect(Rect::everything_right_of(lane.left)).intersect(Rect::everything_left_of(lane.right));
    if !there.is_positive() && held.is_none() {
        return;
    }
    // (All of where it is seen, not only what the pointer is over: a press that comes with the move that brought it there counts.)
    let r = ui.interact(there, Id::unique("home-character-hand"), Sense::click_and_drag());
    let (at, down, pressed, origin_of) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.primary_pressed(), i.pointer.press_origin()));
    let sight = Sight::new(&made.player, shot);
    let ray = |p: egui::Pos2| sight.ray(Vec2::new(p.x - origin.x, p.y - origin.y) * ppp);
    if pressed && held.is_none() && (r.is_pointer_button_down_on() || r.clicked()) {
        if let Some((eye, dir)) = origin_of.or(at).map(ray) {
            made.player.touch.small(small);
            if let Some(hit) = made.player.hit(eye, dir) {
                made.player.press(hit);
                *held = Some(hit);
                ctx.request_repaint();
            }
        }
    }
    if let (Some(hit), Some((eye, dir))) = (*held, at.map(ray)) {
        made.player.drag(eye + dir * hit.depth);
    }
    if held.is_some() && !down {
        *held = None;
        made.player.let_go();
        ctx.request_repaint();
    }
    if held.is_some() {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
    } else if r.hovered() && !down && at.map(ray).is_some_and(|(eye, dir)| made.player.hit(eye, dir).is_some()) {
        ctx.set_cursor_icon(if small { CursorIcon::PointingHand } else { CursorIcon::Grab });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Event, PointerButton, RawInput};
    use orbiters_character::made_up::{character, Build};
    use orbiters_character::touch::Spot;
    use orbiters_ui::offscreen::Offscreen;

    const SIZE: egui::Vec2 = vec2(480.0, 600.0);
    const LANE: Lane = Lane { left: 120.0, right: 360.0, floor: 540.0, height: 420.0 };

    struct Page {
        gpu: Offscreen,
        ctx: Context,
        view: View,
        t: f64,
        still: bool,
        paused: bool,
        unseen: bool,
        /// A button of the page over it, and how often it was pressed.
        over: Option<Rect>,
        pressed: usize,
    }

    impl Page {
        fn on(gpu: Offscreen) -> Self {
            let ctx = Context::default();
            orbiters_ui::install(&ctx);
            Self { gpu, ctx, view: View::default(), t: 0.0, still: false, paused: false, unseen: false, over: None, pressed: 0 }
        }

        fn frame(&mut self, events: Vec<Event>) -> egui::ColorImage {
            self.t += 1.0 / 60.0;
            let screen = Rect::from_min_size(egui::Pos2::ZERO, SIZE);
            let mut input = RawInput { screen_rect: Some(screen), time: Some(self.t), events, ..Default::default() };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().focused = Some(true);
            let window = Window { gpu: Handles::of_offscreen(&self.gpu), still: self.still, paused: self.paused, sparing: false, unseen: self.unseen };
            let (view, over, pressed) = (&mut self.view, self.over, &mut self.pressed);
            let draw = |ui: &mut Ui| {
                ui.painter().rect_filled(screen, 0.0, Color32::from_rgb(14, 16, 22));
                surroundings::mark(ui.painter(), screen);
                tell(ui.ctx(), window.clone());
                view.prepare(ui.ctx());
                view.show(ui, screen, LANE, &Ground::default());
                view.over(ui);
                if let Some(over) = over {
                    *pressed += usize::from(ui.interact(over, Id::unique("over"), Sense::click()).clicked());
                }
            };
            self.gpu.frame(&self.ctx, input, draw, true).expect("a frame").expect("its picture")
        }

        /// How many pixels are not the page's.
        fn drawn(image: &egui::ColorImage) -> usize {
            image.pixels.iter().filter(|p| p.r().abs_diff(14) > 6 || p.g().abs_diff(16) > 6 || p.b().abs_diff(22) > 6).count()
        }
    }

    /// Every shader is compiled as the window's are (optimized, on its own backend) on each GPU it may draw on, and every animation
    /// draws the character on the page.
    #[test]
    fn every_animation_draws_on_every_window_gpu() {
        for adapter in Offscreen::every_window_gpu() {
            let name = adapter.get_info().name;
            let mut page = Page::on(Offscreen::on(adapter).unwrap_or_else(|e| panic!("{name}: {e:#}")));
            page.frame(vec![]);
            page.view.set_character(&page.ctx.clone(), Some(Arc::new(character(Build::DIGITIGRADE))));
            assert!(page.view.ready(), "{name}");
            for act in ACTS {
                page.view.play(act.id);
                (0..4).for_each(|_| drop(page.frame(vec![])));
                page.view.made.as_mut().unwrap().player.seek(act.intro_len + 1.0);
                let n = Page::drawn(&page.frame(vec![]));
                assert!(n > 9000, "{name}, {}: {n} pixels", act.id);
            }
        }
    }

    /// It goes on while it may, stands still where motion is not wanted, keeps its picture while paused, and comes back by itself
    /// after it let the graphics card go.
    #[test]
    fn it_moves_rests_sleeps_and_comes_back() {
        let Ok(gpu) = Offscreen::new() else { return };
        let mut page = Page::on(gpu);
        page.frame(vec![]);
        assert!(!page.view.ready());
        page.view.set_character(&page.ctx.clone(), Some(Arc::new(character(Build::HUMAN))));
        assert!(page.view.ready() && page.view.failed().is_none());
        page.view.play("stroll-in");
        (0..300).for_each(|_| drop(page.frame(vec![])));
        let time = |p: &Page| p.view.made.as_ref().unwrap().player.time;
        assert!(time(&page) > 4.0, "{}", time(&page));
        page.paused = true;
        let (before, first) = (time(&page), Page::drawn(&page.frame(vec![])));
        let after = Page::drawn(&page.frame(vec![]));
        assert!(time(&page) == before && after == first && first > 9000, "{before} {}, {first} {after}", time(&page));
        (page.paused, page.still) = (false, true);
        page.frame(vec![]);
        let stood = page.view.made.as_ref().unwrap().when;
        page.frame(vec![]);
        assert!(page.view.made.as_ref().unwrap().when == stood && Page::drawn(&page.frame(vec![])) > 9000);
        page.still = false;
        page.view.sleep();
        assert!(page.view.is_empty() && page.view.ready());
        page.view.set_character(&page.ctx.clone(), Some(Arc::new(character(Build::HUMAN))));
        (0..6).for_each(|_| drop(page.frame(vec![])));
        assert!(page.view.made.is_some());
        // One that cannot stand is refused in words, and nothing of the one before stays.
        let mut c = character(Build::HUMAN);
        c.meshes.clear();
        page.view.set_character(&page.ctx.clone(), Some(Arc::new(c)));
        page.frame(vec![]);
        assert!(!page.view.ready() && page.view.failed().is_some() && page.view.made.is_none());
        page.view.set_character(&page.ctx.clone(), None);
        assert!(!page.view.ready() && page.view.failed().is_none());
    }

    /// One that came with small pictures moves on as it does when the whole ones are there, and looks as if it had come with them;
    /// one that went in between comes whole.
    #[test]
    fn the_whole_pictures_take_the_place_of_the_small_ones() {
        let Ok(gpu) = Offscreen::new() else { return };
        let mut page = Page::on(gpu);
        let ctx = page.ctx.clone();
        let of = |color: [f32; 4]| {
            let mut c = character(Build::HUMAN);
            c.materials.iter_mut().for_each(|m| m.color = color);
            Arc::new(c)
        };
        let (small, whole) = (of([0.1, 0.2, 0.9, 1.0]), of([0.9, 0.1, 0.1, 1.0]));
        let red = |i: &egui::ColorImage| i.pixels.iter().filter(|p| p.r() > p.b().saturating_add(40)).count();
        let time = |p: &Page| p.view.made.as_ref().unwrap().player.time;
        page.frame(vec![]);
        page.view.set_quick(&ctx, small.clone());
        page.view.play("too-cool");
        (0..60).for_each(|_| drop(page.frame(vec![])));
        let (before, looked) = (time(&page), red(&page.frame(vec![])));
        assert!(page.view.is_quick() && page.view.came() == 1 && looked < 500, "{looked}");
        page.view.complete(&ctx, whole.clone());
        (0..3).for_each(|_| drop(page.frame(vec![])));
        let (after, looks) = (time(&page), red(&page.frame(vec![])));
        assert!(!page.view.is_quick() && page.view.came() == 1 && looks > 5000, "{looks}");
        assert!((0.01..0.2).contains(&(after - before)), "{before} {after}");
        // Nothing of it is there any more when the whole one is.
        page.view.set_quick(&ctx, small.clone());
        page.view.sleep();
        assert!(!page.view.is_quick());
        page.view.complete(&ctx, whole);
        // (It comes in from the side: in its first five frames hardly any of it is on the page.)
        (0..20).for_each(|_| drop(page.frame(vec![])));
        assert!(!page.view.is_quick() && page.view.ready() && red(&page.frame(vec![])) > 5000);
        // Another one that comes in between is not dressed in them.
        page.view.set_quick(&ctx, small.clone());
        page.view.set_character(&ctx, Some(small));
        (0..4).for_each(|_| drop(page.frame(vec![])));
        assert!(!page.view.is_quick() && red(&page.frame(vec![])) < 500);
    }

    /// The mouse beside its face is looked at plainly after a while, not at once; between its eyes they cross; gone, neither stays.
    #[test]
    fn the_mouse_near_its_face_is_looked_at() {
        let Ok(gpu) = Offscreen::new() else { return };
        let mut page = Page::on(gpu);
        page.frame(vec![]);
        page.view.set_character(&page.ctx.clone(), Some(Arc::new(character(Build::HUMAN))));
        page.view.play("too-cool");
        (0..500).for_each(|_| drop(page.frame(vec![])));
        let eyes = |p: &Page| {
            let m = p.view.made.as_ref().unwrap();
            let sight = Sight::new(&m.player, &m.drawn.unwrap().0);
            let [l, r] = [Part::EyeL, Part::EyeR].map(|e| sight.at(m.player.rig.part(&m.player.skel, e).0).unwrap());
            (pos2((l.x + r.x) * 0.5, (l.y + r.y) * 0.5), l.distance(r))
        };
        let looks = |p: &Page| {
            let c = &p.view.made.as_ref().unwrap().player.ctx;
            (c.stare, c.cross)
        };
        let (at, apart) = eyes(&page);
        assert!((LANE.left..LANE.right).contains(&at.x) && apart > 4.0, "{at} {apart}");
        page.frame(vec![Event::PointerMoved(at + vec2(apart * 1.6, -apart * 0.3))]);
        (0..60).for_each(|_| drop(page.frame(vec![])));
        assert!(looks(&page).0 < 0.05, "{:?}", looks(&page));
        (0..100).for_each(|_| drop(page.frame(vec![])));
        assert!(looks(&page).0 > 0.8 && looks(&page).1 < 0.05, "{:?}", looks(&page));
        // (Its head follows the mouse there.)
        for _ in 0..90 {
            let at = eyes(&page).0;
            page.frame(vec![Event::PointerMoved(at)]);
        }
        assert!(looks(&page).1 > 0.8, "{:?}", looks(&page));
        page.frame(vec![Event::PointerGone]);
        (0..150).for_each(|_| drop(page.frame(vec![])));
        assert!(looks(&page).0 < 0.05 && looks(&page).1 < 0.05, "{:?}", looks(&page));
    }

    fn button(pos: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    /// Where a place of it is seen on the page.
    fn seen(p: &Page, spot: Spot) -> egui::Pos2 {
        let m = p.view.made.as_ref().unwrap();
        let at = Sight::new(&m.player, &m.drawn.unwrap().0).at(m.player.aim(spot).at).unwrap();
        pos2(at.x, at.y)
    }

    fn standing(build: Build) -> Option<Page> {
        let mut page = Page::on(Offscreen::new().ok()?);
        page.frame(vec![]);
        page.view.set_character(&page.ctx.clone(), Some(Arc::new(character(build))));
        page.view.play("too-cool");
        (0..420).for_each(|_| drop(page.frame(vec![])));
        Some(page)
    }

    /// A press on the tail takes it along and lets it go; the chest is held too, and pulled it comes along and goes home again.
    #[test]
    fn it_is_held_and_pulled_by_the_pointer() {
        let Some(mut page) = standing(Build::DIGITIGRADE) else { return };
        // Where on the page the bones one may take end.
        let ends = |p: &Page| -> Vec<Vec<egui::Pos2>> {
            let m = p.view.made.as_ref().unwrap();
            let shot = m.drawn.unwrap().0;
            let sight = Sight::new(&m.player, &shot);
            m.player.chains().iter().filter(|c| c.grabbable()).map(|c| c.bones(&m.player.skel).filter_map(|b| sight.at(b.3)).map(|p| pos2(p.x, p.y)).collect()).collect()
        };
        // What of the page's points is this of it, where it is seen.
        let first = |p: &Page, of: &[egui::Pos2], is: &dyn Fn(&Hit) -> bool| {
            let m = p.view.made.as_ref().unwrap();
            let sight = Sight::new(&m.player, &m.drawn.unwrap().0);
            of.iter().copied().find(|p| {
                let (eye, dir) = sight.ray(Vec2::new(p.x, p.y));
                m.player.hit(eye, dir).is_some_and(|h| is(&h))
            })
        };
        // (A hand may be before some of its tail.)
        let tail = ends(&page).into_iter().max_by_key(Vec::len).unwrap();
        let at = first(&page, &tail[3..], &|h| h.link.is_some()).expect("its tail is seen");
        assert!((LANE.left..LANE.right).contains(&at.x), "{at}");
        page.frame(vec![Event::PointerMoved(at)]);
        page.frame(vec![button(at, true)]);
        page.frame(vec![]);
        assert!(page.view.held.is_some());
        let far = at + vec2(-50.0, -110.0);
        page.frame(vec![Event::PointerMoved(far)]);
        (0..60).for_each(|_| drop(page.frame(vec![])));
        let near = ends(&page).into_iter().flatten().map(|p| p.distance(far)).fold(f32::MAX, f32::min);
        assert!(page.view.held.is_some() && near < 0.6 * at.distance(far), "{near}");
        page.frame(vec![button(far, false)]);
        page.frame(vec![]);
        assert!(page.view.held.is_none());
        (0..600).for_each(|_| drop(page.frame(vec![])));
        let hips = |p: &Page| {
            let m = p.view.made.as_ref().unwrap();
            m.player.rig.part(&m.player.skel, Part::Hips).0 / m.player.rig.unit
        };
        // (Its arms are crossed: up the chest from where they lie on it.)
        let low = seen(&page, Spot::Chest);
        let up: Vec<_> = (0..40).map(|i| low - vec2(0.0, 2.0 * i as f32)).collect();
        let chest = first(&page, &up, &|h| h.spot == Spot::Chest).expect("its chest is seen");
        let was = hips(&page);
        page.frame(vec![Event::PointerMoved(chest)]);
        page.frame(vec![button(chest, true)]);
        // (Away from the wall it leans on: into it, it stays.)
        for i in 1..=60 {
            page.frame(vec![Event::PointerMoved(chest - vec2(3.0 * i as f32, 0.0))]);
        }
        let taken = hips(&page).x - was.x;
        assert!(page.view.held.is_some() && taken > 0.05, "{taken}");
        page.frame(vec![button(chest - vec2(180.0, 0.0), false)]);
        (0..700).for_each(|_| drop(page.frame(vec![])));
        assert!(page.view.held.is_none() && (hips(&page).x - was.x).abs() < 0.06, "{} {}", hips(&page), was);
    }

    /// A click of one frame, with the move that brought it there, is a click; beside its body and on what the page draws over it, it is none.
    #[test]
    fn a_click_bumps_it_and_the_page_goes_first() {
        let Some(mut page) = standing(Build::HUMAN) else { return };
        let awake = |p: &Page| p.view.made.as_ref().unwrap().player.touch.awake();
        let beside = pos2(LANE.left + 2.0, LANE.floor - LANE.height + 4.0);
        page.frame(vec![Event::PointerMoved(beside), button(beside, true), button(beside, false)]);
        page.frame(vec![]);
        assert!(!awake(&page), "nothing of it is there");
        let head = seen(&page, Spot::Head);
        page.over = Some(Rect::from_center_size(head, vec2(40.0, 40.0)));
        page.frame(vec![]);
        page.frame(vec![Event::PointerMoved(head), button(head, true), button(head, false)]);
        page.frame(vec![]);
        assert!(!awake(&page) && page.pressed == 1, "the page's button had it");
        page.over = None;
        page.frame(vec![Event::PointerMoved(beside)]);
        page.frame(vec![Event::PointerMoved(head), button(head, true), button(head, false)]);
        let mut said = false;
        for _ in 0..90 {
            page.frame(vec![]);
            said |= !page.view.made.as_ref().unwrap().player.touch.shown().reaction.is_empty();
        }
        assert!(said && page.view.held.is_none());
    }

    /// Where less motion is wanted it stands still and costs nothing; a click makes it do a small thing, and then it stands as before.
    #[test]
    fn standing_still_a_click_is_a_small_thing() {
        let Some(mut page) = standing(Build::HUMAN) else { return };
        page.still = true;
        (0..3).for_each(|_| drop(page.frame(vec![])));
        let when = |p: &Page| p.view.made.as_ref().unwrap().when;
        let time = page.view.made.as_ref().unwrap().player.time;
        let (stood, chest) = (when(&page), seen(&page, Spot::Chest));
        page.frame(vec![Event::PointerMoved(chest)]);
        (0..20).for_each(|_| drop(page.frame(vec![])));
        assert_eq!(when(&page), stood, "the pointer alone moves nothing");
        page.frame(vec![button(chest, true), button(chest, false)]);
        (0..30).for_each(|_| drop(page.frame(vec![])));
        assert!(when(&page) > stood);
        (0..400).for_each(|_| drop(page.frame(vec![])));
        let over = when(&page);
        (0..30).for_each(|_| drop(page.frame(vec![])));
        assert!(when(&page) == over && page.view.made.as_ref().unwrap().player.time == time, "over, and nothing is drawn any more");
    }

    /// On every kind of screen each of its pictures is there for the same number of the screen's, it moves on by exactly that time,
    /// and it has at least sixty a second: whether the window draws all the time, only when it asks for it, or also for something else
    /// that moves, with timers that are late.
    #[test]
    fn it_moves_evenly_on_every_screen() {
        // Something between -1 and 1.
        let uneven = |i: usize| ((i as f64 * 12.9898).sin() * 43758.547).fract();
        for (hz, says, beats) in [(60.0, 60.0, 1), (59.94, 59.94, 1), (90.0, 90.0, 1), (100.0, 100.0, 1), (120.0, 120.0, 2), (119.88, 120.0, 2), (144.0, 144.0, 2), (143.97, 144.0, 2), (165.0, 165.0, 2), (240.0, 240.0, 4)] {
            let period = 1.0 / hz;
            for (known, frames) in [(true, "asked"), (true, "always"), (true, "others"), (false, "asked"), (false, "always")] {
                let beat = Beat { period: if known { period } else { 1.0 / says }, shown: known.then_some(1000.0 * period) };
                let mut last = 1000.3 * period;
                let mut now = last;
                let mut shown: Vec<(i64, f64)> = vec![];
                for i in 0..4000 {
                    let asked = wakes(last, 60.0, Some(beat)).max(now) + 0.0008 * uneven(i).abs();
                    now = match frames {
                        // With each of the screen's pictures, by its own clock or just before.
                        "always" => ((now / period + 0.5).floor() + 1.0) * period + 0.0002 * uneven(i),
                        "others" => asked.min(now + 0.011 * uneven(i).abs()),
                        _ => asked,
                    };
                    if let Some((step, when)) = turn(last, now, 60.0, Some(beat)) {
                        last = when;
                        // The screen shows it at its next picture; making it takes longer than the bit before one.
                        shown.push(((now / period + EARLY).floor() as i64 + 1, step));
                    }
                }
                let (mut even, mut all) = (0, 0);
                for w in shown[20..].windows(2) {
                    all += 1;
                    even += usize::from(w[1].0 - w[0].0 == beats && (w[1].1 / beat.period - beats as f64).abs() < 1e-6);
                }
                // (Not knowing when the screen shows its pictures, a few are there for one more or less.)
                let most = if known { 0 } else { all / 20 };
                assert!(all - even <= most, "{hz} Hz, {known} {frames}: {} of {all} uneven", all - even);
            }
        }
        // Half as many on a battery, and never fewer than half of what is wanted while it is used.
        assert_eq!([60.0, 90.0, 120.0, 144.0, 165.0].map(|hz| each(30.0, Beat { period: 1.0 / hz, shown: None })), [2.0, 3.0, 4.0, 4.0, 5.0]);
    }

    /// Nothing of it is drawn while the screen is locked or off, however often the page is; afterwards it goes on from where it was.
    #[test]
    fn unseen_it_stops_and_goes_on_without_a_jump() {
        let Ok(gpu) = Offscreen::new() else { return };
        let mut page = Page::on(gpu);
        page.frame(vec![]);
        page.view.set_character(&page.ctx.clone(), Some(Arc::new(character(Build::DIGITIGRADE))));
        (0..30).for_each(|_| drop(page.frame(vec![])));
        let time = |page: &Page| page.view.made.as_ref().unwrap().player.time;
        let was = time(&page);
        page.unseen = true;
        (0..60).for_each(|_| drop(page.frame(vec![])));
        assert!(was > 0.0 && time(&page) == was, "{was} to {}", time(&page));
        (page.unseen, page.t) = (false, page.t + 3600.0);
        page.frame(vec![]);
        assert_eq!(time(&page), was, "the hour is not made up for");
        page.frame(vec![]);
        page.frame(vec![]);
        let on = time(&page) - was;
        assert!(on > 0.0 && on < 0.05, "{on}");
    }

    #[test]
    fn it_draws_no_more_than_it_has_to() {
        let Ok(gpu) = Offscreen::new() else { return };
        let w = Window { gpu: Handles::of_offscreen(&gpu), still: false, paused: false, sparing: false, unseen: false };
        assert_eq!(pace(&w, true, true), Some(60.0));
        assert_eq!([pace(&w, false, true), pace(&w, true, false), pace(&Window { sparing: true, ..w.clone() }, true, true)], [Some(30.0); 3]);
        assert_eq!([pace(&Window { still: true, ..w.clone() }, true, true), pace(&Window { paused: true, ..w }, true, true)], [None, None]);
    }
}
