//! The window's background on a sheet (Settings, Appearance: Enzo, 2026-12-08, "use the appearance settings and background used in the desktop window in the overlay").
//!
//! One still picture of it, as the window lays it behind its pages (the scene at its own opacity, the wash, the veil that keeps words at AA: [`crate::appearance::still`]),
//! made once for a look and a sheet's size in pixels, on a thread of its own and on a GPU device given back after it, then kept. A sheet paints it as one textured
//! shape, a texel a pixel: nothing of it is drawn again while nothing changes, and where a part of the sheet is painted again its rows are copied, never worked out
//! ([`orbiters_ui::software`], "a picture laid a texel a pixel"). It never moves on these menus: a pattern that moves would be a new picture of the whole sheet for
//! SteamVR at each step.
//!
//! **Where it lies.** Only on what is as large as a page: a sheet (its head and its page, one picture across both). What floats (the tiles beside the Quick Menu, the
//! ring's cells, the camera's buttons, pills and captions) has the look's surfaces and no picture: a tile shows a dozen dots of a wave, which reads as dirt, and nothing
//! floating has a frame to hold a picture (docs/overlay-design.md, "The background").
//!
//! With no background chosen, with the retro look, and until the picture is there (or where no GPU could make it), a sheet's ground is the page's ink.
// In tests a picture is given ([`with_picture`]), never made: what makes one is not built there.
#![cfg_attr(test, allow(dead_code))]

use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureId, TextureOptions};
use orbiters_core::appearance::{AppearanceSettings, Background};
use orbiters_core::locks::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A sheet in the Quick Menu's units ([`super::zones::Zone::SheetBack`]): what the picture covers, whatever its size in pixels.
pub const SHEET: egui::Vec2 = egui::vec2(704.0, 445.5);
/// How long a look, and a size asked for, stay the same before a picture is made for them (a colour being dragged in Settings, a window being sized).
const SETTLE: Duration = Duration::from_millis(400);
/// A size no sheet asked for this long is no longer waited for.
const ASKED_FOR: Duration = Duration::from_secs(2);
/// No picture is made for a sheet narrower than this many pixels (a part of a few pixels while a window is being sized).
const LEAST: u32 = 96;
/// How many pictures are kept: the sheet's, and one more where a second size shows beside it.
const KEPT: usize = 2;

/// What a picture is made for: the look, and the sheet's size in pixels.
type Key = (AppearanceSettings, [u32; 2]);

/// A picture made.
struct Made {
    of: Key,
    image: Arc<ColorImage>,
    /// Its mean colour: what fades toward a sheet's ground fade to.
    mean: Color32,
    /// The brightest the words of a page lie on over it ([`crate::appearance::Still::ground`]).
    brightest: Option<Color32>,
    /// Told apart from every other picture made in this process.
    number: u64,
}

struct State {
    /// The look the app has now, and since when.
    look: Option<(AppearanceSettings, Instant)>,
    /// The sizes sheets ask for: since when, and when last.
    asked: Vec<([u32; 2], Instant, Instant)>,
    /// The pictures kept, the last one used first.
    made: Vec<Arc<Made>>,
    /// What a thread is making now.
    making: Option<Key>,
    /// What could not be made: not tried again for this look.
    failed: Vec<Key>,
    /// The picture is made at once, on the thread that paints (the screenshots and the bench: what they paint must not depend on when a thread finished).
    at_once: bool,
}

impl State {
    const fn new() -> Self {
        State { look: None, asked: Vec::new(), made: Vec::new(), making: None, failed: Vec::new(), at_once: false }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());
/// Counts what changed in the pictures there are: what is painted over one is out of date once this differs.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// The picture a sheet waits for while its look or its size may still be changing.
static DUE: Due = Due::new();

/// What is painted over a picture is out of date once this differs: another picture is kept, or one waited for may be made now. Watched each turn by what
/// paints the sheets, which then paints them again, and so asks for the picture again.
pub fn generation() -> u64 {
    if DUE.pending() && DUE.ripe(ms(Instant::now())) {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
    GENERATION.load(Ordering::Relaxed)
}

/// From when a picture waited for may be made, so that it is asked for again then. A sheet at rest paints once for a new look, inside the time a look has
/// to stay the same ([`SETTLE`]), gets the last look's picture, and nothing painted it again: the new background came only with the next hover (review of
/// 2b8b3f69). No thread and no timer: a time, read by what already looks each turn ([`generation`]).
struct Due(AtomicU64);

impl Due {
    const fn new() -> Self {
        Due(AtomicU64::new(0))
    }

    /// Asked again from `at` on (milliseconds, [`ms`]). The earliest of what waits: what comes later is waited for again when that one is asked for.
    fn wait(&self, at: u64) {
        let at = at.max(1);
        let _ = self.0.try_update(Ordering::Relaxed, Ordering::Relaxed, |due| (due == 0 || at < due).then_some(at));
    }

    fn pending(&self) -> bool {
        self.0.load(Ordering::Relaxed) != 0
    }

    /// Whether its time has come: said once, and then nothing waits.
    fn ripe(&self, now: u64) -> bool {
        let due = self.0.load(Ordering::Relaxed);
        due != 0 && now >= due && self.0.compare_exchange(due, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }
}

/// `at` in milliseconds of this process's own count, never 0.
fn ms(at: Instant) -> u64 {
    static FROM: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    at.saturating_duration_since(*FROM.get_or_init(Instant::now)).as_millis() as u64 + 1
}

/// Whether a look has a picture behind its pages at all.
fn pictured(a: &AppearanceSettings) -> bool {
    match a.background {
        Background::None => false,
        Background::Picture => a.shown_picture().is_some(),
        _ => true,
    }
}

/// The app's look, said each turn by what follows the settings ([`follow_settings`]). Cheap: a comparison.
pub fn follow(a: &AppearanceSettings) {
    let mut state = STATE.locked();
    if state.look.as_ref().is_some_and(|(look, _)| look == a) {
        return;
    }
    state.look = Some((a.clone(), Instant::now()));
    state.failed.clear();
    // With no background, the page's ink at once. Another look's picture stays under the sheets until this one's is there: a moment of the last waves, not a flash of ink.
    if !pictured(a) && !state.made.is_empty() {
        state.made.clear();
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Takes up the look `settings` ask for in this process ([`crate::appearance::follow`]): the menus beside VRChat's lay the window's background
/// under their sheets, and their words are as readable over it as the window's are.
pub fn follow_settings(settings: &orbiters_core::settings::Settings) {
    follow(&settings.appearance);
    crate::appearance::follow(settings, brightest(), || {});
}

/// From now on a picture is made where it is asked for, before anything is painted over it.
pub fn make_at_once(on: bool) {
    STATE.locked().at_once = on;
}

/// How many bytes the pictures kept take.
pub fn held_bytes() -> usize {
    STATE.locked().made.iter().map(|m| m.image.pixels.len() * 4).sum()
}

/// The brightest the words lie on over this look's picture, for the look's text steps ([`orbiters_ui::look::Tokens::over`]). None while there is none.
pub fn brightest() -> Option<Color32> {
    #[cfg(test)]
    {
        TEST.with(|t| t.borrow().as_ref().and_then(|m| m.brightest))
    }
    #[cfg(not(test))]
    {
        let state = STATE.locked();
        let look = &state.look.as_ref()?.0;
        state.made.iter().find(|m| m.of.0 == *look).and_then(|m| m.brightest)
    }
}

/// What fades toward a sheet's ground fade to: the picture's mean colour, or the page's ink.
pub fn mean() -> Color32 {
    #[cfg(test)]
    let made = TEST.with(|t| t.borrow().clone());
    #[cfg(not(test))]
    let made = STATE.locked().made.first().cloned();
    made.filter(|_| !super::panels::look::retro()).map_or_else(super::panels::look::opaque, |m| m.mean)
}

#[cfg(test)]
thread_local! {
    /// A test's picture, on the thread that paints: tests run side by side in one process and paint what no thread's timing decides.
    static TEST: std::cell::RefCell<Option<Arc<Made>>> = const { std::cell::RefCell::new(None) };
}

/// For a test: `image` as the picture, on this thread, until `f` is over.
#[cfg(test)]
pub fn with_picture<T>(image: ColorImage, f: impl FnOnce() -> T) -> T {
    let px = [image.size[0] as u32, image.size[1] as u32];
    let made = Arc::new(Made { of: (AppearanceSettings::default(), px), mean: mean_of(&image), image: Arc::new(image), brightest: None, number: next_number() });
    struct Restore(Option<Arc<Made>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST.with(|t| *t.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(TEST.with(|t| t.borrow_mut().replace(made)));
    f()
}

fn next_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn mean_of(image: &ColorImage) -> Color32 {
    let n = image.pixels.len().max(1) as u64;
    let sum = image.pixels.iter().fold([0u64; 3], |s, c| [s[0] + c.r() as u64, s[1] + c.g() as u64, s[2] + c.b() as u64]);
    Color32::from_rgb((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8)
}

#[cfg(not(test))]
fn make(key: &Key) -> anyhow::Result<Made> {
    let (a, px) = key;
    #[cfg(all(windows, feature = "ram-study"))]
    let still = if super::ram_study::cuts().no_dx12_ground {
        super::ram_study::render_still_in_subprocess(a, *px, px[0] as f32 / SHEET.x)?
    } else {
        crate::appearance::still(a, orbiters_ui::glow::Mood::Idle, *px, px[0] as f32 / SHEET.x)?
    };
    #[cfg(not(all(windows, feature = "ram-study")))]
    let still = crate::appearance::still(a, orbiters_ui::glow::Mood::Idle, *px, px[0] as f32 / SHEET.x)?;
    anyhow::ensure!(still.px == *px && still.rgba.len() == px[0] as usize * px[1] as usize * 4, "a picture of another size"); // i18n: not shown (a log's line)
    let mut image = ColorImage::from_rgba_premultiplied([px[0] as usize, px[1] as usize], &still.rgba);
    // It hides what is under it, each texel of it: a sheet's ground is never seen through, and its rows are copied.
    for c in &mut image.pixels {
        *c = c.to_opaque();
    }
    Ok(Made { of: key.clone(), mean: mean_of(&image), image: Arc::new(image), brightest: still.ground, number: next_number() })
}

/// Keeps `made`, and lets go of what is no longer the look's.
#[cfg(not(test))]
fn keep(state: &mut State, made: Made) {
    let look = made.of.0.clone();
    state.made.retain(|m| m.of.0 == look && m.of.1 != made.of.1);
    state.made.insert(0, Arc::new(made));
    state.made.truncate(KEPT);
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// What is to be done about the picture a sheet asked for.
#[derive(Debug, PartialEq)]
enum Step {
    /// It is there, cannot be, or is being made.
    Nothing,
    /// Made now, where it is asked for (the screenshots and the bench).
    MakeHere(Key),
    /// Made on a thread of its own.
    Make(Key),
    /// The look or the size may still be changing: asked for again from then on ([`Due`]).
    Wait(Instant),
}

/// A sheet `px` big asks for its picture at `now`: the one there is (its own, or meanwhile another size's or the last look's), and what is to be done for
/// its own. The first one as soon as the look has settled; a look or a size that keeps changing (a colour dragged in Settings, a window being sized) only
/// once it has stopped for [`SETTLE`].
fn asked(state: &mut State, px: [u32; 2], now: Instant) -> (Option<Arc<Made>>, Step) {
    let Some((look, look_since)) = state.look.clone().filter(|(look, _)| pictured(look)) else { return (None, Step::Nothing) };
    let key = (look, px);
    if let Some(at) = state.made.iter().position(|m| m.of == key) {
        // The last one used first: what is let go of when a third size comes is the one no sheet asks for.
        let made = state.made.remove(at);
        state.made.insert(0, made.clone());
        return (Some(made), Step::Nothing);
    }
    let stand_in = state.made.first().cloned();
    if px[0] < LEAST || px[1] < LEAST || state.failed.contains(&key) {
        return (stand_in, Step::Nothing);
    }
    state.asked.retain(|(_, _, last)| now.saturating_duration_since(*last) < ASKED_FOR);
    let since = match state.asked.iter_mut().find(|(asked, ..)| *asked == px) {
        Some((_, since, last)) => {
            *last = now;
            *since
        }
        None => {
            state.asked.push((px, now, now));
            now
        }
    };
    if state.at_once {
        return (stand_in, Step::MakeHere(key));
    }
    let first = stand_in.is_none() && state.asked.len() == 1;
    let from = if first { look_since } else { look_since.max(since) } + SETTLE;
    if now < from {
        return (stand_in, Step::Wait(from));
    }
    if state.making.is_some() {
        return (stand_in, Step::Nothing);
    }
    state.making = Some(key.clone());
    (stand_in, Step::Make(key))
}

/// The picture for a sheet `px` big, if it is there; asks for it otherwise (made on a thread of its own once the look and the size have settled), and gives what there
/// is meanwhile: another size's, or the last look's.
#[cfg(not(test))]
fn wanted(px: [u32; 2]) -> Option<Arc<Made>> {
    let mut state = STATE.locked();
    let (stand_in, step) = asked(&mut state, px, Instant::now());
    let failed = |state: &mut State, key: Key, e: anyhow::Error| {
        crate::overlay::vr_log::line(&format!("orbit ground: the background could not be made, the sheets show the page's ink: {e:#}")); // i18n: not shown (a log's line)
        state.failed.push(key);
    };
    match step {
        Step::Nothing => {}
        Step::Wait(from) => DUE.wait(ms(from)),
        Step::MakeHere(key) => {
            drop(state);
            let made = make(&key);
            let mut state = STATE.locked();
            match made {
                Ok(made) => keep(&mut state, made),
                Err(e) => failed(&mut state, key, e),
            }
            return state.made.first().cloned();
        }
        Step::Make(key) => {
            let spawned = std::thread::Builder::new().name("orbit ground".into()).spawn(move || { // i18n: not shown (a thread's name)
                let made = make(&key);
                let mut state = STATE.locked();
                state.making = None;
                match made {
                    // The look may have changed meanwhile: only the picture of the look there is now is kept.
                    Ok(made) if state.look.as_ref().is_some_and(|(look, _)| *look == made.of.0) => keep(&mut state, made),
                    // The new look's was asked for while this one was being made, and was not started: it is asked for again.
                    Ok(_) => {
                        GENERATION.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(e) => failed(&mut state, key, e),
                }
            });
            if spawned.is_err() {
                state.making = None;
            }
        }
    }
    stand_in
}

#[cfg(test)]
fn wanted(_px: [u32; 2]) -> Option<Arc<Made>> {
    TEST.with(|t| t.borrow().clone())
}

/// Whether a picture is being made or waited for: what paints a sheet looks again soon ([`generation`] says when it came).
pub fn coming() -> bool {
    let state = STATE.locked();
    let Some((look, _)) = state.look.as_ref().filter(|(look, _)| pictured(look)) else { return false };
    let now = Instant::now();
    state.making.is_some() || state.asked.iter().any(|(px, _, last)| now.duration_since(*last) < ASKED_FOR && !state.made.iter().any(|m| m.of.0 == *look && m.of.1 == *px) && !state.failed.iter().any(|f| f.1 == *px))
}

/// Where the textures of the pictures are kept in an interface: one for each picture it painted with.
const TEXTURES: &str = "orbit-ground-textures";

/// A picture's texture in `p`'s interface, and where each point of `rect` (which shows the part `part` of the sheet, in [`SHEET`]'s units from its top left) reads it.
/// None where there is no picture (none chosen, the retro look, not made yet).
fn laid(p: &Painter, rect: Rect, part: Rect) -> Option<(TextureId, Box<dyn Fn(Pos2) -> Pos2>)> {
    if super::panels::look::retro() || rect.width() <= 0.0 || rect.height() <= 0.0 || part.width() <= 0.0 {
        return None;
    }
    let ppp = p.ctx().pixels_per_point();
    // The picture is made for the whole sheet at this painter's pixels, so that a texel is a pixel. How wide in whole pixels, from what is painted: a sheet's
    // back and its page are two pictures of the same width in pixels whose scales differ by a hair (each is rounded to whole pixels its own way), and they
    // must ask for one picture, not two a pixel apart. Its height follows from its width alone.
    let px = size_for(rect.width() * ppp, part.width());
    // Texels a unit of the sheet.
    let scale = px[0] as f32 / SHEET.x;
    let made = wanted(px)?;
    let exact = made.of.1 == px;
    let id = egui::Id::new(TEXTURES);
    let kept = p.ctx().data(|d| d.get_temp::<Arc<Vec<(u64, bool, TextureHandle)>>>(id)).unwrap_or_default();
    let texture = match kept.iter().find(|(number, was_exact, _)| *number == made.number && *was_exact == exact) {
        Some((_, _, texture)) => texture.id(),
        None => {
            // A texel a pixel where the picture is this sheet's size; smoothed while one of another size stands in.
            let options = if exact { TextureOptions::NEAREST } else { TextureOptions::LINEAR };
            let texture = p.ctx().load_texture("orbit ground", egui::ImageData::Color(made.image.clone()), options); // i18n: not shown (a texture's name)
            let texture_id = texture.id();
            let mut list = (*kept).clone();
            // Those of the pictures let go of go with them.
            list.truncate(KEPT * 2 - 1);
            list.insert(0, (made.number, exact, texture));
            p.ctx().data_mut(|d| d.insert_temp(id, Arc::new(list)));
            texture_id
        }
    };
    let size = egui::vec2(made.of.1[0] as f32, made.of.1[1] as f32);
    if exact {
        // In texels: where the part starts, at a whole one, then one for each pixel.
        let start = egui::vec2((part.min.x * scale).round(), (part.min.y * scale).round());
        Some((texture, Box::new(move |at: Pos2| ((start + (at - rect.min) * ppp) / size).to_pos2())))
    } else {
        let per = part.size() / rect.size();
        Some((texture, Box::new(move |at: Pos2| ((part.min.to_vec2() + (at - rect.min) * per) / SHEET).to_pos2())))
    }
}

/// The picture's size for a sheet of which `part_width` units are painted `width_px` pixels wide.
fn size_for(width_px: f32, part_width: f32) -> [u32; 2] {
    let wide = (width_px * SHEET.x / part_width).round().max(1.0);
    [wide as u32, (wide * SHEET.y / SHEET.x).round().max(1.0) as u32]
}

/// Paints the part `part` of the sheet (in [`SHEET`]'s units, from its top left) over `rect`, with corners of `radius`. Says whether it did: where there is no picture
/// nothing is painted, and the caller paints the page's ink.
pub fn paint(p: &Painter, rect: Rect, radius: egui::CornerRadius, part: Rect) -> bool {
    let Some((texture, uv)) = laid(p, rect, part) else { return false };
    p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, Rect::from_min_max(uv(rect.min), uv(rect.max))));
    true
}

#[cfg(all(windows, feature = "ram-study"))]
pub(crate) fn ram_stats() -> (usize, usize) {
    let state = STATE.locked();
    let count = state.made.len();
    let bytes: usize = state.made.iter().map(|m| m.image.pixels.len() * 4).sum();
    (count, bytes)
}

/// The same around `hole`, rounded by `hole_radius`, where what is behind shows (a world turning in a sheet). As [`crate::overlay::worlds::panel::fill_around`]
/// paints a colour.
pub fn paint_around(p: &Painter, rect: Rect, radius: f32, hole: Rect, hole_radius: f32, part: Rect) -> bool {
    let Some((texture, uv)) = laid(p, rect, part) else { return false };
    const PER_CORNER: usize = 9;
    let ring = |r: Rect, radius: f32| -> Vec<Pos2> {
        let corners = [(r.max.x - radius, r.min.y + radius, -90.0f32), (r.max.x - radius, r.max.y - radius, 0.0), (r.min.x + radius, r.max.y - radius, 90.0), (r.min.x + radius, r.min.y + radius, 180.0)];
        corners
            .iter()
            .flat_map(|&(x, y, from)| {
                (0..PER_CORNER).map(move |i| {
                    let (s, c) = (from + 90.0 * i as f32 / (PER_CORNER - 1) as f32).to_radians().sin_cos();
                    egui::pos2(x + c * radius, y + s * radius)
                })
            })
            .collect()
    };
    let (outer, inner) = (ring(rect, radius), ring(hole, hole_radius));
    let mut mesh = egui::epaint::Mesh::with_texture(texture);
    for (o, i) in outer.iter().zip(&inner) {
        mesh.vertices.push(egui::epaint::Vertex { pos: *o, uv: uv(*o), color: Color32::WHITE });
        mesh.vertices.push(egui::epaint::Vertex { pos: *i, uv: uv(*i), color: Color32::WHITE });
    }
    let n = outer.len() as u32;
    for i in 0..n {
        let (o, h) = (i * 2, i * 2 + 1);
        let (o2, h2) = (((i + 1) % n) * 2, ((i + 1) % n) * 2 + 1);
        mesh.indices.extend_from_slice(&[o, o2, h, h, o2, h2]);
    }
    p.add(egui::Shape::mesh(mesh));
    // The edge the mesh leaves rough.
    let edge = egui::Stroke::new(1.0, mean());
    p.rect_stroke(rect, egui::CornerRadius::same(radius as u8), edge, egui::StrokeKind::Inside);
    p.rect_stroke(hole, egui::CornerRadius::same(hole_radius as u8), edge, egui::StrokeKind::Outside);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    impl PartialEq for Made {
        fn eq(&self, other: &Self) -> bool {
            self.number == other.number
        }
    }

    impl std::fmt::Debug for Made {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "picture {} of {:?}", self.number, self.of.1)
        }
    }

    fn picture(w: usize, h: usize) -> ColorImage {
        ColorImage::new([w, h], (0..w * h).map(|i| Color32::from_rgb((i % w % 251) as u8, (i / w % 241) as u8, 7)).collect())
    }

    /// A sheet's ground is the picture, a texel a pixel, each part of the sheet its own part of it; with none it paints nothing and says so.
    #[test]
    fn a_sheet_paints_its_part_of_the_picture_a_texel_a_pixel() {
        // As in a headset: two pixels a unit, the page 44 units under the sheet's top.
        let (w, h) = (1408usize, 891usize);
        let image = picture(w, h);
        let mut canvas = crate::overlay::Canvas::zoomed(w as u32, 792, 1408.0 / 1024.0);
        let page = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 576.0));
        let part = Rect::from_min_size(egui::pos2(0.0, 44.0), egui::vec2(704.0, 396.0));
        let mut painted = false;
        with_picture(image.clone(), || {
            canvas.paint(0.0, |p| painted = paint(p, page, egui::CornerRadius::ZERO, part));
        });
        assert!(painted);
        let px = canvas.pixels();
        for (x, y) in [(2usize, 2usize), (17, 3), (700, 400), (1405, 789)] {
            assert_eq!(px[(y * w + x) * 4..][..4], image.pixels[(y + 88) * w + x].to_array(), "{x},{y}");
        }
        let mut none = true;
        canvas.paint(1.0, |p| none = paint(p, page, egui::CornerRadius::ZERO, part));
        assert!(!none, "no picture: the caller paints the page's ink");
    }

    /// A picture of another size stands in, stretched over the same part, until the sheet's own is there.
    #[test]
    fn a_picture_of_another_size_stands_in() {
        let image = picture(704, 446);
        let mut canvas = crate::overlay::Canvas::zoomed(1408, 792, 1408.0 / 1024.0);
        let page = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 576.0));
        let part = Rect::from_min_size(egui::pos2(0.0, 44.0), egui::vec2(704.0, 396.0));
        let mut painted = false;
        with_picture(image.clone(), || {
            canvas.paint(0.0, |p| painted = paint(p, page, egui::CornerRadius::ZERO, part));
        });
        assert!(painted);
        let px = canvas.pixels();
        // The middle of the page is the middle of its part of the picture: 352 across, 44 + 198 down, of 704 by 445.5.
        let want = image.pixels[(242.0f32 * 446.0 / 445.5) as usize * 704 + 352];
        let at = (396 * 1408 + 704) * 4;
        assert!(px[at..at + 3].iter().zip(want.to_array()).all(|(a, b)| a.abs_diff(b) <= 2), "{:?} against {want:?}", &px[at..at + 4]);
    }

    /// Around a hole, what is behind shows through it, and the picture lies where it does without one.
    #[test]
    fn around_a_hole_the_picture_lies_where_it_does_without_one() {
        let (w, h) = (1408usize, 891usize);
        let image = picture(w, h);
        let mut canvas = crate::overlay::Canvas::zoomed(w as u32, h as u32, 2.0);
        let sheet = Rect::from_min_size(egui::pos2(0.0, 0.0), SHEET);
        let hole = Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(400.0, 300.0));
        let mut painted = false;
        with_picture(image.clone(), || {
            canvas.paint(0.0, |p| painted = paint_around(p, sheet, 14.0, hole, 10.0, sheet));
        });
        assert!(painted);
        let px = canvas.pixels();
        assert_eq!(px[(400 * w + 500) * 4 + 3], 0, "the hole's middle is clear");
        for (x, y) in [(100usize, 100usize), (1000, 500), (60, 700)] {
            assert_eq!(px[(y * w + x) * 4..][..4], image.pixels[y * w + x].to_array(), "{x},{y}");
        }
    }

    /// A sheet's back and its page ask for one picture, whatever the window's scale rounds each of them to (a desktop's menus at 1.37 pixels a unit made two, a
    /// pixel apart, and the bench remade them at each turn).
    #[test]
    fn a_sheets_back_and_its_page_ask_for_one_picture() {
        for scale in [1.0f32, 1.37, 1.5, 1.913, 2.0, 2.4] {
            let back = size_for(704.0 * scale, 704.0);
            // The page's picture is a whole number of pixels wide: the back's width, rounded.
            let page = size_for((704.0 * scale).round(), 704.0);
            assert_eq!(back, page, "at {scale}");
            assert_eq!(back[1], (back[0] as f32 * 445.5 / 704.0).round() as u32);
        }
        assert_eq!(size_for(1408.0, 704.0), [1408, 891], "a headset's two pixels a unit");
    }

    /// Review of 2b8b3f69: another background chosen with a sheet open and the pointer still. The sheet paints once for the new look, inside the time
    /// a look has to stay the same, over the last look's picture, and nothing asked again: the old background stayed until a hover. What is asked for
    /// too early now says from when, that time is kept, and what watches the pictures each turn is told once when it has come; asked again then, the
    /// picture is made.
    #[test]
    fn a_picture_asked_for_too_early_is_asked_for_again_when_its_time_has_come() {
        let px = [704, 446];
        let waves = AppearanceSettings { background: Background::PatternWaves, ..Default::default() };
        let other = AppearanceSettings { accent: [1, 2, 3], ..waves.clone() };
        let began = Instant::now();
        let ms_in = |n: u64| began + Duration::from_millis(n);
        let mut state = State::new();
        // The first picture of all: as soon as the look has been the same for a while.
        state.look = Some((waves.clone(), began));
        assert_eq!(asked(&mut state, px, ms_in(10)), (None, Step::Wait(began + SETTLE)));
        assert_eq!(asked(&mut state, px, began + SETTLE), (None, Step::Make((waves.clone(), px))));
        assert_eq!(asked(&mut state, px, began + SETTLE), (None, Step::Nothing), "being made: not twice");
        let image = picture(8, 8);
        let made = Arc::new(Made { of: (waves.clone(), px), mean: mean_of(&image), image: Arc::new(image), brightest: None, number: next_number() });
        (state.making, state.made) = (None, vec![made.clone()]);
        assert_eq!(asked(&mut state, px, ms_in(1000)), (Some(made.clone()), Step::Nothing));
        // Another look, the sheet at rest: its one paint comes a few milliseconds later. The last look's picture meanwhile, and from when to ask again.
        let changed = ms_in(5000);
        state.look = Some((other.clone(), changed));
        let painted = changed + Duration::from_millis(12);
        assert_eq!(asked(&mut state, px, painted), (Some(made.clone()), Step::Wait(painted + SETTLE)));
        // That time is kept, said once when it has come, and never before.
        let due = Due::new();
        assert!(!due.pending());
        due.wait(5400);
        due.wait(5900);
        assert!(due.pending() && !due.ripe(5399), "not before its time");
        assert!(due.ripe(5400), "the earliest of what waits");
        assert!(!due.ripe(5401) && !due.pending(), "once");
        // Asked again then, by the paint that brought: made.
        assert_eq!(asked(&mut state, px, painted + SETTLE), (Some(made.clone()), Step::Make((other.clone(), px))));
        // A size that keeps changing is not made for: each waits from when it was first asked for, and the one still asked for at its time is made.
        state.making = None;
        let sizing = ms_in(9000);
        assert_eq!(asked(&mut state, [800, 506], sizing).1, Step::Wait(sizing + SETTLE));
        assert_eq!(asked(&mut state, [802, 508], sizing + Duration::from_millis(100)).1, Step::Wait(sizing + Duration::from_millis(100) + SETTLE));
        assert_eq!(asked(&mut state, [802, 508], sizing + Duration::from_millis(500)).1, Step::Make((other, [802, 508])));
        // With no background there is nothing to wait for.
        state.look = Some((AppearanceSettings { background: Background::None, ..Default::default() }, began));
        assert_eq!(asked(&mut state, px, ms_in(20_000)), (None, Step::Nothing));
        assert!(ms(began) >= 1, "a time is never the nothing-waits mark");
    }

    #[test]
    fn only_a_look_with_a_background_has_a_picture() {
        assert!(!pictured(&AppearanceSettings { background: Background::None, ..Default::default() }));
        assert!(pictured(&AppearanceSettings { background: Background::PatternWaves, ..Default::default() }));
    }
}
