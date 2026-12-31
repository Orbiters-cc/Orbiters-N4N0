//! The closing effects shown beside their names in the settings, in the window and in the menus: a small menu drawn by the very shaders that a
//! menu closes with. Each rests on a picture of its middle; the one pointed at, or just chosen, plays. On a Direct3D device of its own, made when
//! they are first looked at and gone with the page. Nothing here waits for the card: a picture shows when it is there. The fireworks have a device of
//! another kind, on a thread ([`super::fireworks`]).

use super::fireworks::{Lights, Menu, Said};
use super::layout::Plane;
use super::render::{Moment, Picture, Renderer};
use egui::{Color32, ColorImage};
use orbiters_core::settings::ClosingEffect;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Texture2D, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};

/// The effects there are to see, in the order they are offered: "None" is the small menu itself, still.
pub const SHOWN: [ClosingEffect; COUNT] = ClosingEffect::ALL;
const COUNT: usize = ClosingEffect::ALL.len();

/// A picture's size and where the small menu lies in it, in units: room above it for flames, and right of it for dust.
pub const SIZE: [f32; 2] = [352.0, 216.0];
const MENU: [f32; 4] = [44.0, 48.0, 224.0, 140.0];
/// How far each is where it rests, of its length: where it is best told from the others.
const RESTS_AT: f32 = 0.46;
/// And a firework: once it burst.
const BURST_AT: f32 = 0.56;
/// Between two plays, the small menu whole.
const WHOLE_FOR: Duration = Duration::from_millis(700);
/// One just chosen plays this many times by itself.
const PLAYS: u32 = 2;
const EVERY: Duration = Duration::from_millis(16);
/// With nothing to draw, the device is let go after this long.
pub const HELD_FOR: Duration = Duration::from_secs(1);

/// What the pictures depend on: another colour or sharpness, and they are made again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub fire: [u8; 3],
    /// The menus' accent: the cells' light, and the small menu's.
    pub accent: [u8; 3],
}

struct Engine {
    renderer: Renderer,
    menu: Picture,
    plane: Plane,
    target: ID3D11Texture2D,
    staging: ID3D11Texture2D,
    /// Drawn and copied, not read yet: whose, and whether it is where it rests.
    coming: Option<(ClosingEffect, bool)>,
}

/// The pictures of a page of settings.
#[derive(Default)]
pub struct Previews {
    engine: Option<Engine>,
    /// The next one, being made: a device takes some tens of milliseconds, which are nobody's frame.
    making: Option<Receiver<Result<Engine, String>>>,
    failed: bool,
    /// The fireworks' thread, and whose picture is still to come from it, and whether that is where it rests.
    lights: Option<Lights>,
    lit: Option<(ClosingEffect, bool)>,
    /// This computer cannot draw them: their names stand alone.
    dark: bool,
    asked: Option<(Colours, u32)>,
    rest: [Option<Arc<ColorImage>>; COUNT],
    /// Which of them are of the colours asked for now.
    resting: [bool; COUNT],
    now: Option<(ClosingEffect, Arc<ColorImage>)>,
    playing: Option<(ClosingEffect, Instant, Option<u32>)>,
    chosen: Option<ClosingEffect>,
    drawn: Option<Instant>,
    /// Counts the pictures that came: another number is something new to show.
    pub version: u64,
}

fn place(effect: ClosingEffect) -> Option<usize> {
    SHOWN.iter().position(|e| *e == effect)
}

impl Previews {
    /// A turn while the page shows: `pointed` plays for as long as it is pointed at, and `chosen` a little when it was just chosen. `sharp`:
    /// pixels a unit. Whether something new shows.
    pub fn turn(&mut self, now: Instant, pointed: Option<ClosingEffect>, chosen: ClosingEffect, colours: Colours, sharp: f32, still: bool) -> bool {
        let px = (sharp.clamp(0.5, 3.0) * SIZE[0]).round() as u32;
        if self.asked != Some((colours, px)) {
            // The colour alone changed: the pictures there stay until theirs of the new colour are.
            if !self.asked.is_some_and(|(was, size)| size == px && was.accent == colours.accent) {
                (self.engine, self.making, self.lights, self.lit) = (None, None, None, None);
                self.resting = [false; COUNT];
            }
            self.asked = Some((colours, px));
            // (The fire's colour is the fire's alone.)
            self.resting = std::array::from_fn(|i| self.resting[i] && SHOWN[i].firework().is_some());
        }
        let before = self.version;
        self.read();
        self.choose(now, pointed, chosen, still);
        if self.failed {
            return false;
        }
        if !self.moving() {
            if self.drawn.is_none_or(|t| now.saturating_duration_since(t) >= HELD_FOR) {
                self.engine = None;
            }
            return self.version != before;
        }
        let Some((effect, at, rests)) = self.next(now) else { return self.version != before };
        if let Some(k) = effect.firework() {
            self.light(now, k, (effect, at, rests), colours, px);
            return self.version != before;
        }
        if self.engine.is_none() {
            let made = self.making.get_or_insert_with(|| {
                let (tell, hear) = sync_channel(1);
                std::thread::spawn(move || drop(tell.send(Engine::new(px, colours))));
                hear
            }).try_recv();
            match made {
                Ok(Ok(engine)) => (self.engine, self.making) = (Some(engine), None),
                Err(TryRecvError::Empty) => return self.version != before,
                failed => {
                    let e = if let Ok(Err(e)) = failed { e } else { "it stopped".into() }; // i18n: not shown (a log's reason)
                    log_warn!("closing effect previews: {e}", e = super::refusal(&e)); // i18n: not shown (a log's line)
                    (self.failed, self.making) = (true, None);
                    return self.version != before;
                }
            }
        }
        self.draw(now, (effect, at, rests), colours);
        self.version != before
    }

    /// What plays from now on.
    fn choose(&mut self, now: Instant, pointed: Option<ClosingEffect>, chosen: ClosingEffect, still: bool) {
        let newly = self.chosen.is_some_and(|c| c != chosen);
        self.chosen = Some(chosen);
        if still {
            self.playing = None;
            return;
        }
        let plays = |e: ClosingEffect| e != ClosingEffect::None && !(self.dark && e.firework().is_some());
        let (pointed, newly) = (pointed.filter(|e| plays(*e)), newly && plays(chosen));
        match (pointed, self.playing) {
            (Some(p), Some((e, ..))) if p == e => {
                if let Some(playing) = self.playing.as_mut() {
                    playing.2 = None;
                }
            }
            (Some(p), _) => self.playing = Some((p, now, None)),
            // No longer pointed at: this play goes to its end.
            (None, Some((e, since, None))) => {
                let done = (now.saturating_duration_since(since).as_secs_f32() / Self::round(e)) as u32;
                self.playing = Some((e, since, Some(done + 1)));
            }
            (None, _) if newly => self.playing = Some((chosen, now, Some(PLAYS))),
            _ => {}
        }
        if let Some((e, since, Some(plays))) = self.playing {
            if now.saturating_duration_since(since).as_secs_f32() >= Self::round(e) * plays as f32 {
                self.playing = None;
            }
        }
        if self.playing.is_none() && self.now.take().is_some() {
            self.version += 1;
        }
    }

    /// One play and the whole menu after it, in seconds.
    fn round(effect: ClosingEffect) -> f32 {
        super::length(effect) + WHOLE_FOR.as_secs_f32()
    }

    /// The picture to draw next, its moment, and whether it is where it rests: the one that plays, then those whose resting picture is still to come.
    fn next(&self, now: Instant) -> Option<(ClosingEffect, f32, bool)> {
        match self.playing {
            Some((effect, since, _)) => {
                // The whole menu first, then its end, then whole again.
                let at = now.saturating_duration_since(since).as_secs_f32() % Self::round(effect) - WHOLE_FOR.as_secs_f32() * 0.35;
                let at = if at > super::length(effect) + 0.15 { 0.0 } else { at.max(0.0) };
                Some((effect, at, false))
            }
            None => self.resting.iter().position(|there| !there).map(|i| (SHOWN[i], super::length(SHOWN[i]) * if SHOWN[i].firework().is_some() { BURST_AT } else { RESTS_AT }, true)),
        }
    }

    /// Firework `k` is asked of its thread, one picture at a time.
    fn light(&mut self, now: Instant, k: usize, (effect, at, rests): (ClosingEffect, f32, bool), colours: Colours, px: u32) {
        if self.lit.is_some() || self.drawn.is_some_and(|t| now.saturating_duration_since(t) < EVERY) {
            return;
        }
        self.drawn = Some(now);
        self.lit = Some((effect, rests));
        self.lights.get_or_insert_with(|| {
            let sharp = px as f32 / SIZE[0];
            let size = [MENU[2], MENU[3]].map(|v| (v * sharp).round() as u32);
            Lights::start([px, (SIZE[1] * sharp).round() as u32], Menu { rgba: small_menu(size, sharp, colours.accent), px: size, at: MENU, pieces: pieces(MENU[2], MENU[3]) })
        }).draw(k, at);
    }

    fn draw(&mut self, now: Instant, (effect, at, rests): (ClosingEffect, f32, bool), colours: Colours) {
        let Some(engine) = self.engine.as_mut() else { return };
        if engine.coming.is_some() || self.drawn.is_some_and(|t| now.saturating_duration_since(t) < EVERY) {
            return;
        }
        self.drawn = Some(now);
        let color = if effect == ClosingEffect::Fire { colours.fire } else { colours.accent };
        // The whole small menu is dust that has yet to leave (a fire smoulders at its edge from its first moment).
        let (effect_drawn, at) = if effect == ClosingEffect::None { (ClosingEffect::Dust, -1.0) } else { (effect, at) };
        let moment = Moment { effect: effect_drawn, color, at, length: super::length(effect_drawn), seed: 7.0, flow: Default::default() };
        match engine.draw(&moment) {
            Ok(()) => engine.coming = Some((effect, rests)),
            Err(e) => {
                log_warn!("closing effect previews: {e}", e = super::refusal(&e)); // i18n: not shown (a log's line)
                self.engine = None;
                self.failed = true;
            }
        }
    }

    /// The pictures the card has finished, if there are any.
    fn read(&mut self) {
        // (Listened to only when something was asked: that their thread rested would be missed, and what is asked next find it gone.)
        if let Some(((effect, rests), said)) = self.lit.and_then(|lit| Some((lit, self.lights.as_ref()?.heard()?))) {
            self.lit = None;
            match said {
                Said::Picture(image) => self.came(effect, rests, image),
                Said::Rested => self.lights = None,
                Said::Refused(at, e) => {
                    log_warn!("closing effect previews: no fireworks, {at}: {e}", at = orbiters_core::app_log::Word(at), e = super::refusal(&e)); // i18n: not shown (a log's line)
                    (self.lights, self.dark) = (None, true);
                    SHOWN.iter().zip(&mut self.resting).filter(|(e, _)| e.firework().is_some()).for_each(|(_, there)| *there = true);
                    self.playing.take_if(|(e, ..)| e.firework().is_some());
                }
            }
        }
        let Some(engine) = self.engine.as_mut() else { return };
        let Some((effect, rests)) = engine.coming else { return };
        let Some(image) = engine.read() else { return };
        engine.coming = None;
        self.came(effect, rests, image);
    }

    fn came(&mut self, effect: ClosingEffect, rests: bool, image: ColorImage) {
        let image = Arc::new(image);
        if rests {
            if let Some(i) = place(effect) {
                self.resting[i] = true;
                self.rest[i] = Some(image);
            }
        } else if self.playing.is_some_and(|(e, ..)| e == effect) {
            self.now = Some((effect, image));
        }
        self.version += 1;
    }

    /// `effect` as it shows now.
    pub fn picture(&self, effect: ClosingEffect) -> Option<&Arc<ColorImage>> {
        match &self.now {
            Some((playing, image)) if *playing == effect => Some(image),
            _ => self.rest[place(effect)?].as_ref(),
        }
    }

    /// One plays, or a picture is still to come: another turn soon.
    pub fn moving(&self) -> bool {
        !self.failed && (self.playing.is_some() || self.resting.contains(&false))
    }

    /// It still holds its device: another turn after [`HELD_FOR`] lets it go. (The fireworks' goes by itself.)
    pub fn holding(&self) -> bool {
        self.engine.is_some()
    }

    /// Every resting picture is there (for a screenshot).
    pub fn settled(&self) -> bool {
        self.failed || !self.resting.contains(&false)
    }

    /// No card, or one these shaders cannot be drawn with: the names stand alone.
    pub fn failed(&self) -> bool {
        self.failed
    }
}

impl Engine {
    fn new(px: u32, colours: Colours) -> Result<Self, String> {
        let (mut device, mut context) = (None, None);
        // SAFETY: valid out parameters.
        unsafe { D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)) }
            .map_err(|e| format!("D3D11CreateDevice: {e}"))?;
        let renderer = Renderer::new(device.ok_or("no device")?, context.ok_or("no context")?)?; // i18n: not shown (a log's reason)
        let sharp = px as f32 / SIZE[0];
        let at = MENU.map(|v| (v * sharp).round() as u32);
        let picture = [at[2], at[3]];
        let menu = Picture::of(renderer.device(), &renderer.texture(picture, Some(&small_menu(picture, sharp, colours.accent)))?)?;
        let size = [px, (SIZE[1] * sharp).round() as u32];
        let target = renderer.texture(size, None)?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut staging = None;
        // SAFETY: a copy of a live texture's description, made one the processor reads; valid out parameters.
        unsafe {
            target.GetDesc(&mut desc);
            (desc.Usage, desc.BindFlags, desc.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            renderer.device().CreateTexture2D(&desc, None, Some(&mut staging)).map_err(|e| format!("CreateTexture2D: {e}"))?;
        }
        let plane = Plane {
            parts: Vec::new(),
            picture,
            target: size,
            offset: [at[0], at[1]],
            lead: 0,
            sharp,
            corner: [0.0; 2],
            at: [[0.0; 4]; 3],
            width_m: 0.0,
            device: None,
        };
        Ok(Self { renderer, menu, plane, target, staging: staging.ok_or("no texture to read")?, coming: None }) // i18n: not shown (a log's reason)
    }

    fn draw(&self, moment: &Moment) -> Result<(), String> {
        self.renderer.draw(&self.plane, [MENU[2], MENU[3]], &self.menu, moment, &self.target)?;
        // SAFETY: two textures of this device, of one size and format.
        unsafe {
            self.renderer.context().CopyResource(&self.staging, &self.target);
            self.renderer.context().Flush();
        }
        Ok(())
    }

    /// What was drawn, once it is there.
    fn read(&self) -> Option<ColorImage> {
        let [w, h] = self.plane.target.map(|v| v as usize);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a texture made to be read, whose rows (`h` of them, `RowPitch` apart, `w` pixels each) are read while it is mapped.
        unsafe {
            self.renderer.context().Map(&self.staging, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut mapped)).ok()?;
            let mut pixels = Vec::with_capacity(w * h);
            for y in 0..h {
                let row = std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize), w * 4);
                pixels.extend(row.chunks_exact(4).map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])));
            }
            self.renderer.context().Unmap(&self.staging, 0);
            Some(ColorImage::new([w, h], pixels))
        }
    }
}

/// The small menu's four tiles, in units: left, top, right, bottom.
fn cards(w: f32, h: f32) -> [[f32; 4]; 4] {
    let (gap, top) = (9.0, 38.0);
    let (tw, th) = ((w - 24.0 - gap) / 2.0, (h - top - 12.0 - gap) / 2.0);
    std::array::from_fn(|i| {
        let (x, y) = (12.0 + (i % 2) as f32 * (tw + gap), top + (i / 2) as f32 * (th + gap));
        [x, y, x + tw, y + th]
    })
}

/// What of it becomes a firework each: its head's two parts, and its tiles in halves (a real menu has more of them).
fn pieces(w: f32, h: f32) -> Vec<[f32; 4]> {
    let halves = cards(w, h).into_iter().flat_map(|[l, t, r, b]| [[l, t, (l + r) * 0.5, b], [(l + r) * 0.5, t, r, b]]);
    [[12.0, 11.0, 28.0, 27.0], [36.0, 11.0, 98.0, 27.0]].into_iter().chain(halves).collect()
}

/// A small menu: its page, its head, four tiles, in the menus' accent.
fn small_menu(px: [u32; 2], sharp: f32, accent: [u8; 3]) -> Vec<u8> {
    let [w, h] = [px[0] as f32 / sharp, px[1] as f32 / sharp];
    let mix = |a: [f32; 3], t: f32| std::array::from_fn::<f32, 3, _>(|i| a[i] + (f32::from(accent[i]) - a[i]) * t);
    let ink = [26.0, 27.0, 32.0];
    let light = |v: f32| [v; 3];
    // Left, top, right, bottom, corner, colour; each over the ones before.
    let mut boxes: Vec<([f32; 5], [f32; 3])> = vec![([0.0, 0.0, w, h, 14.0], ink), ([12.0, 11.0, 28.0, 27.0, 5.0], mix(ink, 1.0)), ([36.0, 16.0, 98.0, 22.0, 3.0], light(225.0))];
    for ([x, y, right, foot], share) in cards(w, h).into_iter().zip([0.62, 0.26, 0.26, 0.42]) {
        let tile = mix([46.0, 48.0, 56.0], share);
        boxes.push(([x, y, right, foot, 9.0], tile));
        boxes.push(([x + 9.0, y + 9.0, x + 21.0, y + 21.0, 4.0], light(238.0)));
        boxes.push(([x + 9.0, foot - 13.0, x + (right - x) * 0.62, foot - 8.0, 2.5], tile.map(|v| v + (255.0 - v) * 0.55)));
    }
    let mut out = Vec::with_capacity(px[0] as usize * px[1] as usize * 4);
    for y in 0..px[1] {
        for x in 0..px[0] {
            let (u, v) = ((x as f32 + 0.5) / sharp, (y as f32 + 0.5) / sharp);
            let mut c = [0.0f32; 4];
            for ([l, t, r, b, round], color) in &boxes {
                let (dx, dy) = (((l + r) / 2.0 - u).abs() - (r - l) / 2.0 + round, ((t + b) / 2.0 - v).abs() - (b - t) / 2.0 + round);
                let away = (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round) * sharp;
                let cover = (0.5 - away).clamp(0.0, 1.0);
                for i in 0..3 {
                    c[i] = c[i] * (1.0 - cover) + color[i] * cover;
                }
                c[3] = c[3] * (1.0 - cover) + 255.0 * cover;
            }
            out.extend(c.map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLOURS: Colours = Colours { fire: [255, 110, 28], accent: [51, 142, 247] };

    fn settle(p: &mut Previews, from: Instant, pointed: Option<ClosingEffect>, chosen: ClosingEffect, wanted: impl Fn(&Previews) -> bool) -> Instant {
        let mut now = from;
        // (The fireworks' programs are made meanwhile, on a computer that may be busy.)
        let until = Instant::now() + Duration::from_secs(40);
        while Instant::now() < until {
            p.turn(now, pointed, chosen, COLOURS, 1.0, false);
            if p.failed() || wanted(p) {
                return now;
            }
            now += Duration::from_millis(17);
            std::thread::sleep(Duration::from_micros(300));
        }
        panic!("the pictures never came");
    }

    /// Nothing was asked of the fireworks for so long that their thread ended, while the page went on: the next one pointed at is asked of another.
    #[test]
    fn fireworks_play_again_after_their_thread_rested() {
        let mut p = Previews { lights: Some(Lights::rested()), resting: [true; COUNT], asked: Some((COLOURS, SIZE[0] as u32)), ..Default::default() };
        let now = Instant::now();
        (0..3).for_each(|_| _ = p.turn(now, None, ClosingEffect::None, COLOURS, 1.0, false));
        p.turn(now, Some(ClosingEffect::Peony), ClosingEffect::None, COLOURS, 1.0, false);
        assert!(p.lit.is_some());
        p.read();
        assert!(!p.dark && p.lights.is_none() && p.playing.is_some());
    }

    /// Each rests on a picture of its own; one pointed at plays and goes back to its rest; Reduce motion keeps them all still. On this computer's
    /// card (skipped without one).
    #[test]
    fn they_rest_and_the_one_pointed_at_plays() {
        let mut p = Previews::default();
        let now = settle(&mut p, Instant::now(), None, ClosingEffect::None, Previews::settled);
        if p.failed() {
            eprintln!("no card: skipped");
            return;
        }
        if p.dark {
            eprintln!("no card for the fireworks: skipped"); // i18n: not shown (a test)
            return;
        }
        let rests: Vec<_> = SHOWN.iter().map(|e| p.picture(*e).unwrap().clone()).collect();
        assert!(rests.windows(2).all(|two| two[0] != two[1]) && !p.moving());
        // "None" is the small menu and nothing of an effect: beside its plain ground, no grain of dust and no ember.
        let (none, plain) = (&rests[0], |c: &Color32| [c.r(), c.g(), c.b()]);
        let [w, h] = none.size;
        let row = |y: usize| none.pixels[y * w..(y + 1) * w].iter().map(plain).collect::<std::collections::HashSet<_>>().len();
        let foot = (0..h).rev().find(|y| row(*y) > 1).expect("a menu");
        assert!((foot.saturating_sub(6)..=foot).all(|y| row(y) <= 8), "its foot is one plain edge");
        let now = settle(&mut p, now, Some(ClosingEffect::Dust), ClosingEffect::None, |p| p.now.is_some());
        assert!(p.moving() && !Arc::ptr_eq(p.picture(ClosingEffect::Dust).unwrap(), &rests[2]));
        assert!(Arc::ptr_eq(p.picture(ClosingEffect::Fire).unwrap(), &rests[1]), "the others rest");
        let now = settle(&mut p, now, None, ClosingEffect::None, |p| !p.moving());
        assert!(Arc::ptr_eq(p.picture(ClosingEffect::Dust).unwrap(), &rests[2]), "back to its rest");
        // The fireworks: burst where they rest, over more of the picture than the small menu; each begins with the menu whole, and plays when pointed at.
        let light = |image: &ColorImage| image.pixels.iter().enumerate().filter(|(i, c)| (i % w < 40 || i % w > 272 || i / w < 44) && u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b()) > 90).count();
        assert_eq!(light(none), 0);
        for (e, image) in SHOWN.iter().zip(&rests).filter(|(e, _)| e.firework().is_some()) {
            assert!(light(image) > w * h / 400, "{e:?}: {} lit round the menu", light(image));
        }
        let now = settle(&mut p, now, Some(ClosingEffect::Peony), ClosingEffect::None, |p| p.now.is_some());
        assert!(!Arc::ptr_eq(p.picture(ClosingEffect::Peony).unwrap(), &rests[6]) && light(p.picture(ClosingEffect::Peony).unwrap()) < w * h / 400);
        let now = settle(&mut p, now, None, ClosingEffect::None, |p| !p.moving());
        // One just chosen plays by itself, and ends.
        let now = settle(&mut p, now, None, ClosingEffect::Fire, |p| p.now.is_some());
        let now = settle(&mut p, now, None, ClosingEffect::Fire, |p| !p.moving());
        p.turn(now, Some(ClosingEffect::Fire), ClosingEffect::Fire, COLOURS, 1.0, true);
        assert!(!p.moving(), "still with Reduce motion");
    }
}
