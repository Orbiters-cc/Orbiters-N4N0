//! How the app looks (Settings, Appearance): what the settings say, taken up in what is drawn next, in the window and in
//! the overlay alike, and the window's background with the rules of when it may move.
//!
//! In the headset and beside VRChat's menus: the colours and the font, never the background. Those panels keep their own
//! ink (they lie on VRChat's menus), and the accent they follow is the app's unless one was picked for them.

use egui::{Color32, Painter, Rect};
use orbiters_core::appearance::{AppearanceSettings, Background, BackgroundColors, BackgroundGrain, BackgroundStyle, Tint, ACCENT};
use orbiters_core::settings::{OrbitSettings, Settings};
use orbiters_ui::background::{self, Backdrop, Finish, Scene};
use orbiters_ui::look::{self, Look};
use orbiters_ui::{anim, faces, looks, theme};

pub fn tint(t: Tint) -> look::Tint {
    match t {
        Tint::Zinc => look::Tint::Zinc,
        Tint::Graphite => look::Tint::Graphite,
        Tint::Slate => look::Tint::Slate,
        Tint::Moss => look::Tint::Moss,
        Tint::Stone => look::Tint::Stone,
        Tint::Plum => look::Tint::Plum,
        Tint::Black => look::Tint::Black,
    }
}

pub const TINTS: [Tint; 7] = [Tint::Zinc, Tint::Graphite, Tint::Slate, Tint::Moss, Tint::Stone, Tint::Plum, Tint::Black];

fn color([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The colours chosen, before they are made readable ([`look::passing`]).
pub fn look(a: &AppearanceSettings) -> Look {
    Look { tint: tint(a.tint), accent: color(a.accent) }
}

/// How things are drawn, as `a` says ([`orbiters_ui::looks`]).
pub fn looks(a: &AppearanceSettings) -> looks::Looks {
    use orbiters_core::appearance::{Corners, Fill, WindowTheme};
    let fill = |f: Fill| match f {
        Fill::Transparent => looks::Fill::Transparent,
        Fill::Plain => looks::Fill::Plain,
        Fill::Translucent => looks::Fill::Translucent,
        Fill::Glass => looks::Fill::Glass,
    };
    looks::Looks {
        theme: match a.theme() {
            WindowTheme::Normal => looks::Theme::Normal,
            WindowTheme::Retro => looks::Theme::Retro { color: color(a.retro_color()), pictures: a.retro_pictures() },
            WindowTheme::PixelArt => looks::Theme::Cells(looks::Art::Pixels),
            WindowTheme::Ascii => looks::Theme::Cells(looks::Art::Ascii),
        },
        corners: match a.corners() {
            Corners::Rounded => looks::Corners::Rounded,
            Corners::Squircle => looks::Corners::Squircle,
            Corners::Bevel => looks::Corners::Bevel,
            Corners::Rabbet => looks::Corners::Rabbet,
            Corners::Sharp => looks::Corners::Sharp,
        },
        elements: fill(a.elements()),
        frames: fill(a.frames()),
    }
}

/// A look chosen whole: surfaces, accent and what a background is drawn in.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Its name in the person's language is `orbiters_i18n::tr` of it.
    pub name: &'static str,
    pub tint: Tint,
    pub accent: [u8; 3],
    pub colors: BackgroundColors,
}

impl Palette {
    pub fn look(&self) -> Look {
        Look { tint: tint(self.tint), accent: color(self.accent) }
    }

    pub fn is(&self, a: &AppearanceSettings) -> bool {
        a.tint == self.tint && a.accent == self.accent
    }

    pub fn apply(&self, a: &mut AppearanceSettings) {
        (a.tint, a.accent, a.background_colors) = (self.tint, self.accent, self.colors);
    }
}

use orbiters_i18n::mark;

/// Orbiters' own first; then the website's four palettes for profiles (their signature colour), then the app's.
pub static PALETTES: [Palette; 8] = [
    // (its background in the accent's green, as Orbiters' own look has it since 2026-12-08: [`orbiters_core::appearance::DEFAULT_BACKGROUND_COLORS`])
    Palette { name: "Orbiters", tint: Tint::Zinc, accent: ACCENT, colors: orbiters_core::appearance::DEFAULT_BACKGROUND_COLORS },
    Palette { name: mark("Aurora"), tint: Tint::Plum, accent: [0xb7, 0x8a, 0xff], colors: BackgroundColors::Aurora },
    Palette { name: mark("Ember"), tint: Tint::Stone, accent: [0xff, 0xab, 0x76], colors: BackgroundColors::Ember },
    Palette { name: mark("Lagoon"), tint: Tint::Slate, accent: [0x64, 0xde, 0xc3], colors: BackgroundColors::Lagoon },
    Palette { name: mark("Daydream"), tint: Tint::Graphite, accent: [0xed, 0x91, 0xbe], colors: BackgroundColors::Daydream },
    Palette { name: mark("Midnight"), tint: Tint::Black, accent: [0x6f, 0xa8, 0xff], colors: BackgroundColors::Accent },
    Palette { name: mark("Meadow"), tint: Tint::Moss, accent: [0xa8, 0xd8, 0x6c], colors: BackgroundColors::Accent },
    Palette { name: mark("Moonlight"), tint: Tint::Graphite, accent: [0xd9, 0xdc, 0xe3], colors: BackgroundColors::Accent },
];

/// Accents to press: Orbiters green, then around the wheel, then none.
pub const ACCENTS: [[u8; 3]; 10] = [
    ACCENT,
    [0x64, 0xde, 0xc3],
    [0x48, 0xc8, 0xff],
    [0x6f, 0xa8, 0xff],
    [0x9b, 0x9c, 0xff],
    [0xb7, 0x8a, 0xff],
    [0xed, 0x91, 0xbe],
    [0xff, 0xab, 0x76],
    [0xa8, 0xd8, 0x6c],
    [0xd9, 0xdc, 0xe3],
];

pub fn scene(b: Background) -> Scene {
    match b {
        Background::None => Scene::None,
        Background::AeroShards => Scene::AeroShards,
        Background::AeroShards2 => Scene::AeroShards2,
        Background::NeonGlyphs => Scene::NeonGlyphs,
        Background::Grainient => Scene::Grainient,
        Background::GradientWaves => Scene::GradientWaves,
        Background::PatternWaves => Scene::PatternWaves,
        Background::GradientAscii => Scene::GradientAscii,
        Background::LeafShadow => Scene::WindowLight,
        Background::WoolStitches => Scene::WoolStitches,
        Background::SheddingMoon => Scene::SheddingMoon,
        Background::LanternHill => Scene::LanternHill,
        Background::RingedGiant => Scene::RingedGiant,
        Background::KoiPond => Scene::KoiPond,
        Background::RainOnGlass => Scene::RainOnGlass,
        Background::DottedNebula => Scene::DottedNebula,
        // Drawn by the window itself ([`Wallpaper`]), not as a scene.
        Background::Picture | Background::SeeThrough => Scene::None,
    }
}

/// The scenes, in the website's order (a picture of one's own is offered after them).
pub const BACKGROUNDS: [Background; 16] = [
    Background::None,
    Background::AeroShards,
    Background::AeroShards2,
    Background::NeonGlyphs,
    Background::Grainient,
    Background::GradientWaves,
    Background::PatternWaves,
    Background::GradientAscii,
    Background::LeafShadow,
    Background::WoolStitches,
    Background::SheddingMoon,
    Background::LanternHill,
    Background::RingedGiant,
    Background::KoiPond,
    Background::RainOnGlass,
    Background::DottedNebula,
];

/// A background in the colours `colors` gives it under the app's accent.
pub fn backdrop_in(scene: Scene, colors: BackgroundColors, accent: [u8; 3]) -> Backdrop {
    let hex = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    // The website's palettes (`AppearanceControls.jsx`): their three colours, and the signature colour.
    let palette = |primary: u32, c: [u32; 3]| Backdrop { scene, colors: c.map(hex), primary: hex(primary), finish: Finish::default() };
    match colors {
        BackgroundColors::Own => Backdrop::of(scene),
        BackgroundColors::Aurora => palette(0xb78aff, [0x171420, 0x643c91, 0x257a84]),
        BackgroundColors::Ember => palette(0xffab76, [0x201019, 0xb95349, 0xad793f]),
        BackgroundColors::Lagoon => palette(0x64dec3, [0x081b27, 0x246779, 0x457b68]),
        BackgroundColors::Daydream => palette(0xed91be, [0x241527, 0x976080, 0x565aa4]),
        // As the website's own colours step: near black, a muted middle, the colour itself (Orbiters - N4N0's own look's, the setup's too).
        BackgroundColors::Accent => Backdrop::in_accent(scene, color(accent)),
    }
}

pub fn backdrop(a: &AppearanceSettings) -> Backdrop {
    backdrop_in(scene(a.background), a.background_colors, a.accent).finished(Finish { rain: false, ..finish(a) })
}

/// What is done to the background's picture: its style, and rain over a picture or a video of the person's own.
pub fn finish(a: &AppearanceSettings) -> Finish {
    Finish {
        style: match a.background_style() {
            BackgroundStyle::Normal => background::Style::Normal,
            BackgroundStyle::PixelArt => background::Style::Pixels,
            BackgroundStyle::Ascii => background::Style::Characters,
        },
        grain: match a.background_grain {
            BackgroundGrain::Small => background::Grain::Small,
            BackgroundGrain::Medium => background::Grain::Medium,
            BackgroundGrain::Large => background::Grain::Large,
        },
        rain: a.shown_picture().is_some() && a.custom.rain,
    }
}

/// What must be made on the GPU before the background of `a` shows ([`background::ahead`]).
pub fn made_for(a: &AppearanceSettings) -> background::Key {
    let finish = finish(a);
    if a.shown_picture().is_some() && finish.changes() { background::Key::media(finish) } else { background::Key::from(&backdrop(a)) }
}

/// The longest side of the person's own picture under `finish`, when it needs no more than that: some pixels or characters
/// are made of it, or a pane of wet glass.
fn enough_for(finish: Finish) -> Option<u32> {
    match (finish.rain, finish.style) {
        (true, _) => Some(960),
        (false, background::Style::Normal) => None,
        (false, _) => Some(480),
    }
}

/// The ground of the app's window where no background lies over it, in the look of `a`: what its frames are cleared with.
pub fn plain_ground(a: &AppearanceSettings) -> Color32 {
    if let Some(c) = retro_of(a) {
        return orbiters_ui::retro::tokens(c).ink_950;
    }
    look::Tokens::of(&look(a)).ink_950
}

/// The one colour of the retro theme, when that is the window's.
pub fn retro_of(a: &AppearanceSettings) -> Option<Color32> {
    (a.theme() == orbiters_core::appearance::WindowTheme::Retro).then(|| color(a.retro_color()))
}

/// The retro theme's colours and letters, when it is the window's ([`orbiters_ui::retro`]): whether it is.
fn follow_retro(a: &AppearanceSettings, woken: impl FnOnce() + Send + 'static) -> bool {
    let Some(c) = retro_of(a) else { return false };
    theme::set_retro(c);
    theme::set_over_background(false);
    faces::choose(faces::RETRO, woken);
    true
}

/// The font the window is drawn in: the one chosen, but for what the theme has of its own ([`faces::choose`]).
pub fn window_face(a: &AppearanceSettings) -> std::borrow::Cow<'_, str> {
    use orbiters_core::appearance::WindowTheme;
    match a.theme() {
        WindowTheme::Normal => a.font.as_str().into(),
        WindowTheme::PixelArt => format!("{}{}", faces::PIXELS, a.font).into(),
        WindowTheme::Ascii | WindowTheme::Retro => faces::RETRO.into(),
    }
}

/// [`follow`] for the window in Optimized mode, which draws nothing behind its pages.
pub fn follow_in_plain_window(settings: &Settings, woken: impl FnOnce() + Send + Clone + 'static) {
    if !follow_retro(&settings.appearance, woken.clone()) {
        theme::set_look_over(&look(&settings.appearance), None);
        faces::choose(&window_face(&settings.appearance), woken);
    }
}

/// Takes up how the window is drawn, apart from its colours: the window alone, each frame ([`looks::set`]).
pub fn follow_looks(settings: &Settings) {
    looks::set(looks(&settings.appearance));
    orbiters_ui::glass::tune(glass(&settings.appearance));
}

/// What glass is like, as `a` says; as ever while nothing is made of it (its settings are not shown then).
pub fn glass(a: &AppearanceSettings) -> orbiters_ui::glass::Tuning {
    if !a.has_glass() {
        return orbiters_ui::glass::Tuning::USUAL;
    }
    let g = a.glass.bounded();
    let part = |percent: u8| f32::from(percent) / 100.0;
    orbiters_ui::glass::Tuning { blur: part(g.blur), bend: part(g.refraction), light: part(g.edge_light), tint: part(g.tint), colour: part(g.saturation) }
}

/// Takes up the colours and the font `settings` ask for in this process, the words' steps for lying on `over` at its brightest (the
/// menus beside VRChat's: the sheets' ground, `overlay::orbit::ground::follow_settings`); `woken` once a font being read is there.
pub fn follow(settings: &Settings, over: Option<Color32>, woken: impl FnOnce() + Send + 'static) {
    theme::set_look_over(&look(&settings.appearance), over);
    faces::choose(&settings.appearance.font, woken);
}

/// [`follow`] for the window, whose words may lie on a background. Cheap to ask each frame: what it works out is kept in `wallpaper`.
pub fn follow_in_window(settings: &Settings, wallpaper: &mut Wallpaper, woken: impl FnOnce() + Send + Clone + 'static) {
    if follow_retro(&settings.appearance, woken.clone()) {
        return;
    }
    let (b, _, ground) = wallpaper.wanted(&settings.appearance);
    let over = if b.scene != Scene::None { Some(ground) } else { wallpaper.picture_under(&settings.appearance).map(|(_, ground)| ground) };
    let over = over.or_else(|| orbiters_ui::see_through::now().map(|g| g.brightest()));
    // Elements that let the page shine through hold it at a brightness of their own.
    let brighter = |a: Color32, b: Color32| if look::luminance(a) >= look::luminance(b) { a } else { b };
    let over = [over, orbiters_ui::surface::brightest(&looks::now())].into_iter().flatten().reduce(brighter);
    theme::set_look_over(&look(&settings.appearance), over);
    faces::choose(&window_face(&settings.appearance), woken);
}

/// What anything drawn now is drawn in: something kept is out of date once this differs.
pub fn drawn_in() -> (u32, u32) {
    (theme::generation(), faces::generation())
}

/// The menus beside VRChat's, in the app's accent unless one was picked for them.
pub fn orbit(settings: &Settings) -> OrbitSettings {
    let mut orbit = settings.orbit;
    if !orbit.has_own_accent() {
        let c = look::passing(color(settings.appearance.accent), tint(settings.appearance.tint));
        orbit.accent = [c.r(), c.g(), c.b()];
    }
    orbit
}

/// Whether the system asks for less motion (Windows' Animation effects off).
pub fn system_reduces_motion() -> bool {
    !cfg!(test) && background::system_reduces_motion()
}

/// What decides whether a background moves: the setup's window follows the same rules.
pub use orbiters_ui::background::Motion;

/// How long one background takes to come over another (the website's).
const CROSSFADE: f64 = background::CROSSFADE;
/// A scene that never got to move shows itself as it is by then: some draw themselves in over their first seconds.
const SHOWN_BY: f64 = background::SHOWN_BY;

/// The window's background: which scene shows and which it came over, and how far each has moved.
#[derive(Default)]
pub struct Wallpaper {
    /// The scene and the one it came over ([`background::Stage`], the setup's too).
    stage: background::Stage,
    /// What the settings say it is, worked out when they change: the background, its veil, the brightest words lie on.
    worked_out: Option<(AppearanceSettings, (Backdrop, f32, Color32))>,
    /// The person's own picture, while it is chosen or fading out.
    picture: Option<Picture>,
    /// The person's own picture shows as soon as it is read, over nothing else first (the menus', which go on from what they showed last).
    at_once: bool,
    /// What the pointer does over it, for the rain.
    touching: background::Touching,
    /// The GPU refused the finish of the person's own picture: it shows as it is.
    unfinished: bool,
    /// New Year's Day: the fireworks over it.
    night: background::Night,
}

/// A picture or a video of the person's own, read on a thread of its own, then on the screen ([`crate::wallpaper_picture`]):
/// a video's last picture shown first (or the one that stands for it), then the video itself from there while the window may
/// move ([`crate::wallpaper_video`]). Whatever pauses it, the picture on the screen stays.
struct Picture {
    name: String,
    /// The blur it was read with (the filter is drawn over it each frame and needs no reading).
    look: orbiters_core::appearance::CustomLook,
    coming: Option<std::sync::mpsc::Receiver<Option<crate::wallpaper_picture::Shown>>>,
    texture: Option<egui::TextureHandle>,
    peak: Color32,
    /// Where in a video the picture shown is, in seconds, once there is one.
    at: Option<f64>,
    /// How much of it shows (it comes over what was there, and goes the same way).
    shown: f32,
    live: Option<crate::wallpaper_video::LiveVideo>,
    /// The longest side it was read at ([`enough_for`]).
    most: Option<u32>,
    /// What a finish is laid over, while there is one.
    media: Option<background::Media>,
    /// How long its rain ran, in seconds.
    rained: f64,
}

impl Picture {
    /// `image` is what shows now: what `finish` is laid over, when it changes anything.
    fn take_media(&mut self, image: &std::sync::Arc<egui::ColorImage>, finish: Finish) {
        let before = self.media.take();
        if finish.changes() {
            let (version, drawn) = before.map_or((0, Default::default()), |m| (m.version + 1, m.drawn));
            self.media = Some(background::Media { image: image.clone(), version, drawn });
        }
    }
}

/// Whether the finish over `m` is on the screen.
fn drawn(m: &background::Media) -> bool {
    m.drawn.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether two looks blur alike (what the picture is read with).
fn blurs_alike(a: &orbiters_core::appearance::CustomLook, b: &orbiters_core::appearance::CustomLook) -> bool {
    let (a, b) = (a.bounded(), b.bounded());
    a.blur == b.blur && (!a.blurs() || (a.blur_amount == b.blur_amount && a.lens_shape == b.lens_shape))
}

/// The filter over the person's own picture or video: its colour (the page's own dark unless another is chosen) and opacity.
pub fn filter_of(a: &AppearanceSettings) -> (Color32, f32) {
    let c = a.custom.bounded();
    (c.filter_color.map_or_else(theme::ink_950, color), c.filter_opacity)
}

impl Wallpaper {
    /// The background the settings ask for and its veil.
    fn wanted(&mut self, a: &AppearanceSettings) -> (Backdrop, f32, Color32) {
        match &self.worked_out {
            Some((of, out)) if of == a => *out,
            _ => {
                let b = backdrop(a);
                let (veil, ground) = b.under(&look::Tokens::of(&look(a)));
                self.worked_out = Some((a.clone(), (b, veil, ground)));
                (b, veil, ground)
            }
        }
    }

    /// Its scene cannot be drawn yet: it comes in once it can ([`background::Stage::not_drawn_yet`]).
    pub fn not_drawn_yet(&mut self, now: f64) {
        self.stage.not_drawn_yet(now);
    }

    /// It hides what is under it: nothing else need be drawn behind the pages.
    pub fn covers(&self, a: &AppearanceSettings) -> bool {
        if a.background == Background::Picture {
            return self.stage.settled() && self.picture.as_ref().is_some_and(|p| p.texture.is_some() && p.shown >= 1.0 && a.shown_picture() == Some(p.name.as_str()));
        }
        self.stage.covers(scene(a.background))
    }

    /// The veil and the brightest words lie on over the person's own picture, once it is there.
    fn picture_under(&self, a: &AppearanceSettings) -> Option<(f32, Color32)> {
        let p = self.picture.as_ref().filter(|p| p.texture.is_some() && a.shown_picture() == Some(p.name.as_str()))?;
        let tokens = look::Tokens::of(&look(a));
        let (filter, opacity) = theme::in_tokens(&tokens, || filter_of(a));
        Some(background::under_filtered(p.peak, filter, opacity, &tokens))
    }

    /// The background the settings ask for, then the person's own picture over it when that is the one chosen.
    pub fn paint(&mut self, painter: &Painter, rect: Rect, a: &AppearanceSettings, motion: Motion) -> bool {
        self.paint_with(painter, rect, a, motion, false)
    }

    /// [`Wallpaper::paint`], with fireworks over it when there are to be any: through its finish, where it has one.
    pub fn paint_with(&mut self, painter: &Painter, rect: Rect, a: &AppearanceSettings, motion: Motion, fireworks: bool) -> bool {
        // A background the GPU refused is left out (the page shows without it, never a black frame): said once, by its id.
        for scene in background::take_refused() {
            self.unfinished |= scene == Scene::Media.id();
            log_warn!("background left out, the GPU refused it: {scene}", scene = orbiters_core::app_log::Word(scene));
        }
        let (wanted, veil, ground) = self.wanted(a);
        let own = self.picture_under(a).map(|(_, ground)| (self.own(a), ground));
        let (under, ground) = own.unwrap_or((wanted, ground));
        let show = orbiters_fireworks::shown::backgrounds().first();
        // (A system that asks for less motion has none, whatever the background is.)
        let motion_here = Motion { reduced: motion.reduced || (fireworks && background::system_reduces_motion()), ..motion };
        let fire = self.night.step(painter.ctx(), show, fireworks, motion_here, &under, background::brightness(ground));
        let through = fire.filter(|_| background::goes_through(&under));
        let running = self.stage.paint_under(painter, rect, wanted, veil, motion, through.filter(|_| own.is_none()));
        self.paint_picture(painter, rect, a, motion, through.filter(|_| own.is_some()));
        if let Some(fire) = fire.filter(|_| through.is_none()) {
            background::paint_fire(painter, egui::Id::unique("orbiters-wallpaper-fireworks"), rect, &fire);
        }
        running
    }

    /// The person's own picture as a background that fireworks rise over.
    fn own(&self, a: &AppearanceSettings) -> Backdrop {
        let page = theme::ink_950();
        Backdrop { scene: Scene::Media, colors: [page; 3], primary: page, finish: if self.unfinished { Finish::default() } else { finish(a) } }
    }

    /// Gives the person's own picture back: Optimized draws none. Never for a window merely hidden, or left while VRChat runs (batch 1235:
    /// another background showed in its place until it was read again, and then the video's first picture): a video's decoder goes by itself.
    pub fn release_picture_texture(&mut self) -> bool {
        let Some(p) = self.picture.as_mut() else { return false };
        if let Some(live) = p.live.take() {
            p.at = Some(live.at());
        }
        if p.texture.is_none() {
            return false;
        }
        p.texture = None;
        p.media = None;
        p.coming = None;
        true
    }

    /// The person's own picture: read when it is chosen, over the page "cover" under the website's wash and the veil that keeps
    /// words readable, coming and going as the scenes do; given back once it is gone.
    fn paint_picture(&mut self, painter: &Painter, rect: Rect, a: &AppearanceSettings, motion: Motion, fire: Option<background::Fire>) {
        let ctx = painter.ctx().clone();
        let wanted = a.shown_picture();
        let custom = a.custom.bounded();
        let finish = if self.unfinished { Finish::default() } else { finish(a) };
        let most = enough_for(finish);
        let needs_reload = wanted.is_some_and(|n| self.picture.as_ref().is_some_and(|p| p.name == n && ((p.texture.is_none() && p.coming.is_none() && p.shown > 0.0) || p.most != most || !blurs_alike(&p.look, &custom))));
        if let Some(name) = wanted.filter(|n| needs_reload || self.picture.as_ref().is_none_or(|p| p.name != *n)) {
            let (to, from) = std::sync::mpsc::channel();
            let (read, woken) = (name.to_string(), ctx.clone());
            let work = move || {
                let _ = to.send(crate::wallpaper_picture::load_as(&read, &custom, most));
                woken.request_repaint();
            };
            // No thread to be had: no picture, the page as it is.
            let _ = std::thread::Builder::new().name("background picture".into()).spawn(work); // i18n: not shown (a thread's name)
            // The same picture read again (another blur): what shows stays until the new one is there.
            let prev = self.picture.take().filter(|p| p.name == name);
            let (peak, shown, texture, at, media, rained) = prev.map_or((Color32::BLACK, 0.0, None, None, None, 0.0), |p| (p.peak, p.shown, p.texture, p.live.as_ref().map(|l| l.at()).or(p.at), p.media, p.rained));
            self.picture = Some(Picture { name: name.to_string(), look: custom, coming: Some(from), texture, peak, at, shown, live: None, most, media, rained });
        }
        let at_once = self.at_once;
        let Some(p) = self.picture.as_mut() else { return };
        if let Some(Ok(read)) = p.coming.as_ref().map(|c| c.try_recv()) {
            p.coming = None;
            if let Some(read) = read {
                p.peak = read.peak;
                p.at.get_or_insert(read.at);
                let image = std::sync::Arc::new(read.image);
                p.take_media(&image, finish);
                match p.texture.as_mut() {
                    Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                    None => p.texture = Some(ctx.load_texture("orbiters-wallpaper-picture", image, egui::TextureOptions::LINEAR)), // i18n: not shown (a texture's name)
                }
            }
        }
        let goal = if wanted == Some(p.name.as_str()) && p.texture.is_some() { 1.0 } else { 0.0 };
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.1);
        // Towards its goal and no further: one all there stays so (it once went a step back every other frame, what is under it showing through).
        let step = dt / CROSSFADE as f32;
        p.shown = if motion.reduced || at_once { goal } else { p.shown + (goal - p.shown).clamp(-step, step) };
        if p.shown <= 0.0 && goal == 0.0 {
            // Gone (another chosen, or none): what it held is given back. One that could not be read stays unread.
            if wanted != Some(p.name.as_str()) {
                self.picture = None;
            }
            return;
        }
        // A video plays while the window may move, from the picture shown on; it pauses otherwise and its last picture stays.
        if orbiters_core::appearance::is_video_name(&p.name) && p.texture.is_some() && p.coming.is_none() && goal > 0.0 {
            let moves = motion.moves();
            if moves && p.live.as_ref().is_none_or(|l| l.name != p.name || l.most != most || !blurs_alike(&l.look, &custom)) {
                let woken = ctx.clone();
                let at = p.live.take().map(|l| l.at()).or(p.at).unwrap_or(0.0);
                p.live = crate::wallpaper_video::LiveVideo::start(&p.name, custom, most, p.peak, at, move || woken.request_repaint());
            }
            if let Some(live) = p.live.as_ref() {
                live.set_speed(custom.speed);
                live.beat(moves);
                if moves {
                    // One with few pictures a second (a slow one, slowed down) goes on although none asked for a frame meanwhile.
                    ctx.request_repaint_after(crate::wallpaper_video::HEARTBEAT / 2);
                }
                (p.peak, p.at) = (live.peak(), Some(live.at()));
                if let Some(image) = live.take().map(std::sync::Arc::new) {
                    p.take_media(&image, finish);
                    // (Under a finish the picture itself shows only until that is drawn.)
                    if let Some(t) = p.texture.as_mut().filter(|_| !p.media.as_ref().is_some_and(drawn)) {
                        t.set(image, egui::TextureOptions::LINEAR);
                    }
                }
            }
        } else {
            p.live = None;
        }
        let Some(texture) = p.texture.as_ref() else { return };
        theme::set_over_background(true);
        let k = anim::ease::out_cubic(p.shown);
        let tokens = look::Tokens::of(&look(a));
        let (filter, opacity) = filter_of(a);
        let veil = background::under_filtered(p.peak, filter, opacity, &tokens).0;
        let finished = p.media.as_ref().filter(|_| finish.changes());
        if !finished.is_some_and(drawn) {
            paint_cover(painter, rect, texture, k);
        }
        if let Some(media) = finished {
            let rains = finish.rain && motion.moves();
            let hand = self.touching.follow(&ctx, rect, anim::time(&ctx), rains);
            if rains {
                p.rained += f64::from(dt);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.0 / Scene::Media.fps()));
            }
            // (It falls from where a pane is wet already.)
            let time = if motion.still() { background::Time::STILL } else { background::Time { hand, ..background::Time::moved(8.0 + p.rained) } };
            background::paint_media(painter, egui::Id::unique("orbiters-wallpaper-finish"), rect, media, finish, time, background::Laid { fade: k, veil: if fire.is_some() { veil } else { 0.0 }, tinted: if fire.is_some() { (filter, opacity) } else { (filter, 0.0) }, fire, ..background::Laid::PAGE });
        }
        // (With fireworks in the picture, the filter and the veil are in it too, under them.)
        let inside = fire.is_some() && finished.is_some_and(drawn);
        if opacity > 0.002 && !inside {
            painter.rect_filled(rect, 0.0, theme::alpha(filter, opacity * k));
        }
        if veil * k > 0.002 && !inside {
            painter.rect_filled(rect, 0.0, theme::black(veil * k));
        }
        if p.shown < 1.0 && motion.focused {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.0 / 60.0));
        }
    }

    /// Paints it over `rect` (the whole window, over its glow). Says whether it moves now.
    #[cfg(test)]
    fn paint_as(&mut self, painter: &Painter, rect: Rect, wanted: Backdrop, veil: f32, motion: Motion) -> bool {
        self.stage.paint(painter, rect, wanted, veil, motion)
    }
}

/// What lies behind the window's pages as one still picture, for SteamVR's dashboard tab, which shows the window's Home but
/// paints on the CPU (`overlay::tab`): RGBA, opaque, `px` big.
pub struct Still {
    pub rgba: Vec<u8>,
    pub px: [u32; 2],
    /// The brightest the page's words lie on over it, as [`follow_in_window`] gives the window's colours (`None`: the glow alone,
    /// nothing behind the pages).
    pub ground: Option<Color32>,
}

/// The longest a picture of the person's own is waited for before the still is made without it.
const PICTURE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The window's background (its glow, the scene chosen or the person's own picture) drawn as the window draws it, by its own
/// [`Wallpaper`], at rest: one picture `px` pixels big at `ppp` pixels a point, on a GPU device made for it and given back
/// after it (`Offscreen::for_one_picture`). In `mood`'s glow, as the window's while it records. Blocking: call it on a
/// thread of its own.
pub fn still(a: &AppearanceSettings, mood: orbiters_ui::glow::Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<Still> {
    let mut gpu = orbiters_ui::offscreen::Offscreen::for_one_picture()?;
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(px[0] as f32 / ppp, px[1] as f32 / ppp));
    // At rest: its still frame (what reduced motion shows), at once, nothing fading in.
    let motion = Motion { animate: false, while_playing: false, reduced: true, focused: false, playing: true, resting: true };
    let mut wallpaper = Wallpaper::default();
    let started = std::time::Instant::now();
    let tokens = look::Tokens::of(&look(a));
    // On this thread alone: the colours the settings ask for, and nothing said of a background to the rest of the process (the
    // menus around VRChat's beside the tab).
    theme::in_tokens(&tokens, || {
        theme::with_background(false, || {
            let mut t = 0.0;
            loop {
                // The person's own picture is read on a thread of its own: the still waits for it (not for ever).
                let coming = wallpaper.picture.as_ref().is_none_or(|p| p.coming.is_some());
                let waits = a.background == Background::Picture && a.shown_picture().is_some() && !wallpaper.covers(a) && coming && started.elapsed() < PICTURE_WAIT;
                let mut input = egui::RawInput { screen_rect: Some(screen), time: Some(t), ..Default::default() };
                input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(ppp), focused: Some(false), ..Default::default() });
                let image = gpu.frame(
                    &ctx,
                    input,
                    |ui| {
                        let full = ui.max_rect();
                        if wallpaper.covers(a) {
                            ui.painter().rect_filled(full, 0.0, theme::ink_950());
                        } else {
                            orbiters_ui::glow::paint(ui.painter(), full, mood);
                        }
                        wallpaper.paint(ui.painter(), full, a, motion);
                    },
                    !waits,
                )?;
                if let Some(image) = image {
                    let (b, _, ground) = wallpaper.wanted(a);
                    let ground = if b.scene != Scene::None { Some(ground) } else { wallpaper.picture_under(a).map(|(_, ground)| ground) };
                    let rgba = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                    return Ok(Still { rgba, px: [image.width() as u32, image.height() as u32], ground });
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                t += 0.02;
            }
        })
    })
}


/// The window's background as it opens, frame by frame (batch 1213, the menus' Best look: "the background copy of the orbiters n4n0 desktop
/// window will be animated ... using the background opening animation every time we open the menu and open a page"). The very [`Wallpaper`]
/// the window lays behind its pages, from its first frame as when the window opens: the scene comes in, gets going on the window's own ease
/// ([`EASE`]), then eases to rest. On a GPU device of its own, which it holds while it lives: whoever plays it lets it go when it is done.
pub struct Opening {
    gpu: orbiters_ui::offscreen::Offscreen,
    ctx: egui::Context,
    wallpaper: Wallpaper,
    look: AppearanceSettings,
    mood: orbiters_ui::glow::Mood,
    px: [u32; 2],
    ppp: f32,
    /// The time of its frames, from its first, in seconds; and from when it eases to rest.
    t: f64,
    /// The time its frames are counted from (a video's go on over several openings).
    from: f64,
    resting_from: Option<f64>,
    /// It never eases to rest: the scene goes on moving as in the window, for as long as frames are asked (the menus' Best look while a menu is up:
    /// the owner, 2026-12-13, "the background is not animated, it was moving a bit at first and then stopped").
    moving: bool,
}

/// Whether the background of `a` is a video of the person's own.
fn plays_video(a: &AppearanceSettings) -> bool {
    a.shown_picture().is_some_and(orbiters_core::appearance::is_video_name)
}

fn opening_wallpaper(a: &AppearanceSettings) -> Wallpaper {
    Wallpaper { at_once: plays_video(a), ..Default::default() }
}

/// How long a frame of the opening lasts: as the window's scenes run (most at 30 a second).
pub const OPENING_FRAME: f64 = 1.0 / 30.0;
/// It eases to rest once the scene has moved this long: past where every scene has drawn itself in ([`SHOWN_BY`], Aero Shards 2's intro).
fn opening_moves_for(a: &AppearanceSettings) -> f64 {
    if scene(a.background) == Scene::AeroShards2 { 3.9 } else { SHOWN_BY }
}
/// The longest it may take, whatever happens: a frame that takes long does not keep it going.
const OPENING_MOST: f64 = 6.0;

impl Opening {
    /// Makes a GPU device for it. Blocking (some hundreds of milliseconds): on a thread of its own.
    pub fn new(a: &AppearanceSettings, mood: orbiters_ui::glow::Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<Self> {
        let gpu = orbiters_ui::offscreen::Offscreen::for_one_picture()?;
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        Ok(Opening { gpu, ctx, wallpaper: opening_wallpaper(a), look: a.clone(), mood, px, ppp, t: 0.0, from: 0.0, resting_from: None, moving: false })
    }

    /// From its first frame again, for this look and this size. A video of the person's own goes on from where it was.
    pub fn restart(&mut self, a: &AppearanceSettings, px: [u32; 2], ppp: f32) {
        if plays_video(a) && self.look == *a {
            (self.px, self.ppp, self.from) = (px, ppp, self.t);
            return;
        }
        self.from = 0.0;
        // A new interface too: the scene's textures are of the size it was drawn at, and its time starts again from 0.
        self.ctx = egui::Context::default();
        orbiters_ui::install(&self.ctx);
        (self.wallpaper, self.look, self.px, self.ppp, self.t, self.resting_from) = (opening_wallpaper(a), a.clone(), px, ppp, 0.0, None);
    }

    /// From now on it never eases to rest ([`Opening::next`] then says when its coming in is over, and goes on moving), or it does.
    pub fn keep_moving(&mut self, on: bool) {
        self.moving = on;
    }

    /// Whether frames after its coming in still move: it is kept moving and has a scene, or a video of the person's own (a picture only fades in).
    pub fn still_moves(&self) -> bool {
        self.moving && (scene(self.look.background) != Scene::None || plays_video(&self.look))
    }

    /// Whether the person's own picture is being read.
    fn reading(&self) -> bool {
        self.wallpaper.picture.as_ref().is_none_or(|p| p.coming.is_some())
    }

    /// One frame of it at its time, drawn by the window's own [`Wallpaper`].
    fn frame(&mut self, a: &AppearanceSettings, motion: Motion) -> anyhow::Result<egui::ColorImage> {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(self.px[0] as f32 / self.ppp, self.px[1] as f32 / self.ppp));
        let tokens = look::Tokens::of(&look(a));
        let (t, ppp, mood) = (self.t, self.ppp, self.mood);
        let (gpu, ctx, wallpaper) = (&mut self.gpu, &self.ctx, &mut self.wallpaper);
        theme::in_tokens(&tokens, || {
            theme::with_background(false, || {
                let mut input = egui::RawInput { screen_rect: Some(screen), time: Some(t), ..Default::default() };
                input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(ppp), focused: Some(true), ..Default::default() });
                gpu.frame(
                    ctx,
                    input,
                    |ui| {
                        let full = ui.max_rect();
                        if wallpaper.covers(a) {
                            ui.painter().rect_filled(full, 0.0, theme::ink_950());
                        } else {
                            orbiters_ui::glow::paint(ui.painter(), full, mood);
                        }
                        wallpaper.paint(ui.painter(), full, a, motion);
                    },
                    true,
                )
            })
        })?
        .ok_or_else(|| anyhow::anyhow!("no frame")) // i18n: not shown (a log's line)
    }

    /// Its frame `t` seconds after its first (later than the frame before), and whether it is the last (the scene at rest). Kept moving
    /// ([`Opening::keep_moving`]): whether its coming in is over, the scene going on moving.
    pub fn next(&mut self, t: f64) -> anyhow::Result<(Still, bool)> {
        self.t = (self.from + t).max(self.t);
        let a = self.look.clone();
        let moves_for = opening_moves_for(&a);
        let moved = self.wallpaper.stage.moved().unwrap_or(0.0);
        // Its last stretch eases it to rest, as the window's does when nobody touches it: past the part that draws itself in, never stopped short of it.
        if self.resting_from.is_none() && moved >= moves_for - 0.15 && !self.still_moves() {
            self.resting_from = Some(self.t);
        }
        let resting = self.resting_from.is_some();
        let motion = Motion { animate: true, while_playing: true, reduced: false, focused: true, playing: false, resting };
        // Its very first frame is drawn twice: the scene's textures are made on the first, which shows the glow alone, and the frame after would
        // jump from that glow to the scene's ground.
        if self.wallpaper.stage.moved().is_none() && scene(a.background) != Scene::None {
            self.frame(&a, motion)?;
        }
        // A video is there from the first frame on: what the menus showed before stays until then.
        let since = std::time::Instant::now();
        while plays_video(&a) && !self.wallpaper.covers(&a) && since.elapsed() < PICTURE_WAIT {
            self.frame(&a, motion)?;
            if !self.reading() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let image = self.frame(&a, motion)?;
        let (b, _, ground) = self.wallpaper.wanted(&a);
        let ground = if b.scene != Scene::None { Some(ground) } else { self.wallpaper.picture_under(&a).map(|(_, ground)| ground) };
        let rgba = image.pixels.iter().flat_map(|c| c.to_array()).collect();
        let at_rest = resting && self.wallpaper.stage.at_rest();
        // With no scene, the person's own picture comes over the glow as the window's does, and that is all.
        let done = if scene(a.background) == Scene::None {
            self.t >= CROSSFADE && (a.background != Background::Picture || self.wallpaper.covers(&a))
        } else {
            at_rest
        };
        let done = if self.still_moves() && scene(a.background) == Scene::None { true } else if self.still_moves() { moved >= moves_for - 0.15 || self.t >= OPENING_MOST } else { done || self.t >= OPENING_MOST };
        Ok((Still { rgba, px: [image.width() as u32, image.height() as u32], ground }, done))
    }
}

/// `texture` over `rect` "cover" (its middle, as much as fills it), at `presence`, under the website's wash toward the page (a
/// quarter at the top, three quarters at the bottom). The filter and the veil are laid over it by the caller.
fn paint_cover(painter: &Painter, rect: Rect, texture: &egui::TextureHandle, presence: f32) {
    let size = texture.size_vec2();
    let k = (rect.width() / size.x.max(1.0)).max(rect.height() / size.y.max(1.0));
    let seen = egui::vec2(rect.width() / (size.x * k), rect.height() / (size.y * k));
    let uv = Rect::from_center_size(egui::pos2(0.5, 0.5), seen);
    // What shows of it at each edge (the page under it shows the rest): premultiplied, as egui's meshes are.
    let at = |share: f32| {
        let v = (255.0 * presence * (1.0 - share)).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgba_premultiplied(v, v, v, v)
    };
    let mut mesh = egui::Mesh::with_texture(texture.id());
    let (top, bottom) = (at(0.25), at(0.75));
    mesh.vertices = vec![
        egui::epaint::Vertex { pos: rect.left_top(), uv: uv.left_top(), color: top },
        egui::epaint::Vertex { pos: rect.right_top(), uv: uv.right_top(), color: top },
        egui::epaint::Vertex { pos: rect.right_bottom(), uv: uv.right_bottom(), color: bottom },
        egui::epaint::Vertex { pos: rect.left_bottom(), uv: uv.left_bottom(), color: bottom },
    ];
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    painter.add(mesh);
}

/// The dot of VRChat's servers' state (status.vrchat.com), the same in the window and the overlay (here, below both:
/// `layers`).
pub fn service_tone(health: crate::controller::vrchat_service::Health) -> orbiters_ui::widgets::Tone {
    use crate::controller::vrchat_service::Health;
    use orbiters_ui::widgets::Tone;
    match health {
        Health::Unknown => Tone::Off,
        Health::Operational => Tone::Ok,
        Health::Maintenance | Health::Minor => Tone::Warn,
        Health::Major | Health::Critical => Tone::Danger,
    }
}

/// A look as the screenshots' and the paint bench's `--appearance <palette>[:<font>[:<background>[:<its colours>[:<its style>[:<its size>]]]]]` says it.
pub(crate) fn parse(text: &str) -> Option<AppearanceSettings> {
    let mut parts = text.split(':');
    let mut a = AppearanceSettings::default();
    let palette = parts.next().unwrap_or_default();
    if palette.eq_ignore_ascii_case("retro") {
        // `retro[:<its colour, #rrggbb>[:pictures]]`: the retro theme, its pictures in their own colours with the last word.
        a.theme = Some(orbiters_core::appearance::WindowTheme::Retro);
        if let Some(code) = parts.next().filter(|c| !c.is_empty()) {
            let c = look::parse_hex(code)?;
            a.retro_color = Some([c.r(), c.g(), c.b()]);
        }
        a.retro_pictures = parts.next().map(|w| w == "pictures");
        return Some(a);
    }
    // `pixel-art` or `ascii` for a palette: that theme in Orbiters' own colours, the other parts as ever.
    let cells = match palette.to_ascii_lowercase().as_str() {
        "pixel-art" => Some(orbiters_core::appearance::WindowTheme::PixelArt),
        "ascii" => Some(orbiters_core::appearance::WindowTheme::Ascii),
        _ => None,
    };
    if cells.is_some() {
        a.theme = cells;
    } else if !palette.is_empty() {
        PALETTES.iter().find(|p| p.name.eq_ignore_ascii_case(palette))?.apply(&mut a);
    }
    // No font named: the look's own (Nunito); named empty (`aurora::`), Orbiters' own face.
    if let Some(font) = parts.next() {
        a.font = font.to_string();
    }
    // A background named: drawn in the palette's own colours unless a fourth part names others (the default look's are the accent's).
    if let Some(id) = parts.next().filter(|b| !b.is_empty()) {
        a.background = background_named(id)?;
        a.background_colors = BackgroundColors::Own;
    }
    // A fourth part: the colours the background is drawn in, as Settings names them in its file (`accent`, `aurora`...).
    if let Some(colors) = parts.next().filter(|c| !c.is_empty()) {
        a.background_colors = serde_json::from_value(serde_json::Value::String(colors.to_string())).ok()?;
    }
    // A fifth and a sixth: its style (`pixel-art`, `ascii`) and how big that is (`small`, `large`).
    if let Some(style) = parts.next().filter(|s| !s.is_empty()) {
        a.background_style = serde_json::from_value(serde_json::Value::String(style.to_string())).ok()?;
    }
    if let Some(grain) = parts.next().filter(|g| !g.is_empty()) {
        a.background_grain = serde_json::from_value(serde_json::Value::String(grain.to_string())).ok()?;
    }
    Some(a)
}

/// A background by its scene's id (`pattern-waves`), or `picture`.
pub(crate) fn background_named(id: &str) -> Option<Background> {
    match id {
        "picture" => return Some(Background::Picture),
        "see-through" => return Some(Background::SeeThrough),
        _ => {}
    }
    BACKGROUNDS.into_iter().find(|b| scene(*b).id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, RawInput};
    use std::time::Duration;

    const MOVING: Motion = Motion { animate: true, while_playing: false, reduced: false, focused: true, playing: false, resting: false };

    /// `--appearance` (the screenshots', the paint bench's).
    #[test]
    fn a_look_names_its_background_s_colours_too() {
        let a = parse("orbiters:nunito:pattern-waves:accent").unwrap();
        assert_eq!((a.accent, a.font.as_str(), a.background, a.background_colors), (ACCENT, "nunito", Background::PatternWaves, BackgroundColors::Accent));
        // Without the fourth part, the palette's own stay.
        assert_eq!(parse("orbiters:nunito:pattern-waves").unwrap().background_colors, BackgroundColors::Own);
        assert!(parse("orbiters:nunito:pattern-waves:no-such-colours").is_none());
    }

    #[test]
    fn a_background_moves_only_where_it_is_looked_at_and_costs_a_game_nothing() {
        assert!(MOVING.moves());
        for still in [
            Motion { focused: false, ..MOVING },
            Motion { resting: true, ..MOVING },
            Motion { playing: true, ..MOVING },
            Motion { reduced: true, ..MOVING },
            Motion { animate: false, ..MOVING },
            Motion { playing: true, while_playing: true, focused: false, ..MOVING },
            Motion { playing: true, while_playing: true, reduced: true, ..MOVING },
        ] {
            assert!(!still.moves(), "{still:?}");
        }
        assert!(Motion { playing: true, while_playing: true, ..MOVING }.moves());
    }

    /// Every background offered is saved by the id its scene has (the website's), each scene once: both Aero Shards among
    /// them, the first under its first id (batch 1129 E round 3).
    #[test]
    fn every_background_is_saved_by_its_scene_s_id_and_both_aero_shards_are_offered() {
        let ids: Vec<&str> = BACKGROUNDS.iter().map(|b| scene(*b).id()).collect();
        assert_eq!(ids, Scene::ALL.map(Scene::id), "the website's order, every scene");
        for b in BACKGROUNDS {
            assert_eq!(serde_json::to_value(b).unwrap(), serde_json::json!(scene(b).id()), "{b:?}");
            assert_eq!(Scene::of_id(scene(b).id()), Some(scene(b)));
        }
        assert_eq!(scene(Background::AeroShards).id(), "aero-shards");
        assert_eq!(scene(Background::AeroShards2).id(), "aero-shards-2");
        assert_ne!(Scene::AeroShards.fps(), Scene::AeroShards2.fps(), "each its own");
    }

    #[test]
    fn every_palette_is_readable_as_it_is_and_orbiters_is_the_look_there_was() {
        assert_eq!(look(&AppearanceSettings::default()), Look::ORBITERS);
        assert!(PALETTES[0].is(&AppearanceSettings::default()));
        // Orbiters' own palette chosen on Orbiters' own look changes nothing of it: its background keeps the accent's green (Enzo, 2026-12-08).
        let mut own = AppearanceSettings::default();
        PALETTES[0].apply(&mut own);
        assert_eq!(own.background_colors, AppearanceSettings::default().background_colors);
        for p in &PALETTES {
            assert_eq!(look::passing(color(p.accent), tint(p.tint)), color(p.accent), "{}: its accent is used as it is", p.name);
            let mut a = AppearanceSettings::default();
            p.apply(&mut a);
            assert!(p.is(&a));
        }
        for a in ACCENTS {
            for t in TINTS {
                assert_eq!(look::passing(color(a), tint(t)), color(a), "{a:?} on {t:?}");
            }
        }
        let distinct: std::collections::HashSet<_> = PALETTES.iter().map(|p| (p.look(), p.name)).collect();
        assert_eq!(distinct.len(), PALETTES.len());
    }

    /// Verification of b1208, O2: the small grey words (the captions over Home's features, the status rows' names) where the waves' brightest dots pass behind
    /// them, at Orbiters N4N0's look. Measured in the app's Home: (7, 55, 31) at a crest near the window's top, (13, 50, 31) under the page's heading; they read
    /// 4.48:1 and 4.72:1 with the captions lightened for the waves' colour alone. They are at AA, as every word over a background is.
    #[test]
    fn the_quiet_words_of_orbiters_look_are_readable_over_its_brightest_dots() {
        let a = AppearanceSettings::default();
        let mut wallpaper = Wallpaper::default();
        let (_, _, ground) = wallpaper.wanted(&a);
        let t = look::Tokens::of(&look(&a)).over(ground);
        for dot in [Color32::from_rgb(7, 55, 31), Color32::from_rgb(13, 50, 31)] {
            assert!(look::contrast(t.fg_3, dot) >= look::AA, "{:?} on {dot:?}: {:.2}", t.fg_3, look::contrast(t.fg_3, dot));
        }
        assert!(look::contrast(t.fg_2, ground) >= look::AA);
    }

    #[test]
    fn the_menus_beside_vrchat_s_follow_the_accent_until_they_have_their_own() {
        let mut s = Settings::default();
        assert_eq!(orbit(&s), s.orbit, "as they were");
        s.appearance.accent = [0xb7, 0x8a, 0xff];
        assert_eq!(orbit(&s).accent, [0xb7, 0x8a, 0xff]);
        // A dark accent is theirs as it is drawn in the app.
        s.appearance.accent = [0x10, 0x10, 0x60];
        assert!(look::contrast(color(orbit(&s).accent), theme::base::INK_750) >= look::AA);
        // One picked for them stays, the first green too.
        s.orbit.accent_own = true;
        assert_eq!(orbit(&s).accent, OrbitSettings::FIRST_ACCENT);
        s.orbit.accent_own = false;
        s.orbit.accent = [1, 2, 3];
        assert_eq!(orbit(&s).accent, [1, 2, 3], "picked before they could follow");
    }

    /// The setup draws in Orbiters - N4N0's own look (`orbiters_ui::own_look`, the owner's of 2026-12-13: "the same font, animated
    /// background and primary colors as the default theme"): it is exactly what a new install's settings ask for, its colours,
    /// font, background in its colours and the switches of its motion. A change of the app's default look fails here until the
    /// setup's follows.
    #[test]
    fn a_new_install_s_look_is_the_one_the_setup_draws_in() {
        use orbiters_ui::own_look;
        let a = AppearanceSettings::default();
        assert_eq!(look(&a), own_look::LOOK);
        assert_eq!(a.font, own_look::FONT);
        assert_eq!(backdrop(&a), own_look::backdrop());
        assert_eq!((a.animate, a.animate_while_playing), (own_look::ANIMATE, own_look::ANIMATE_WHILE_PLAYING));
        assert!(a.is_orbiters());
    }

    fn frame(ctx: &egui::Context, t: f64, focused: bool, mut f: impl FnMut(&Painter) -> bool) -> (bool, Duration) {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut input = RawInput { time: Some(t), screen_rect: Some(rect), focused, ..Default::default() };
        input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { focused: Some(focused), ..Default::default() });
        let mut running = false;
        let mut out = ctx.run_ui(input, |ui| running = f(ui.painter()));
        out.textures_delta.clear();
        (running, out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay))
    }

    /// New Year's Day: fireworks over the background chosen, one after another, for as long as they are asked for and the window may move; the
    /// choice is the same after as before, and with Reduce motion, away from the window or beside a game there are none.
    #[test]
    fn fireworks_rise_over_the_background_only_while_they_are_asked_for_and_it_may_move() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let a = AppearanceSettings::default();
        let before = a.clone();
        let mut w = Wallpaper::default();
        let mut t = 0.0;
        let mut go = |w: &mut Wallpaper, motion: Motion, fireworks: bool, seconds: f64| {
            for _ in 0..(seconds * 30.0) as usize {
                t += 1.0 / 30.0;
                frame(&ctx, t, motion.focused, |p| w.paint_with(p, rect, &a, motion, fireworks));
            }
        };
        let gone = |w: &Wallpaper| w.night.share() <= 0.0;
        go(&mut w, MOVING, false, 0.5);
        assert!(gone(&w), "on any other day");
        go(&mut w, MOVING, true, 4.0);
        assert!(w.night.share() >= 1.0 || background::system_reduces_motion());
        go(&mut w, MOVING, false, 4.0);
        assert!(gone(&w), "the day is over");
        for still in [Motion { reduced: true, ..MOVING }, Motion { focused: false, ..MOVING }, Motion { playing: true, ..MOVING }] {
            go(&mut w, MOVING, true, 4.0);
            go(&mut w, still, true, 0.1);
            assert!(gone(&w), "{still:?}");
        }
        assert!(a == before);
        theme::set_over_background(false);
    }

    /// Batch 1235, row 8 and row 10: while VRChat runs, or in a window drawn for the first time then, what shows is the last picture of the video, with no
    /// decoder; and behind the menus' pages with Best look the video plays, going on from one opening to the next.
    #[cfg(windows)]
    #[test]
    fn a_video_keeps_its_last_picture_while_vrchat_runs_and_plays_behind_the_menus() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let dusk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/testdata/dusk-320x180-2s.mp4");
        let own = orbiters_core::paths::stand_ins().join("wallpaper-in-vr.mp4");
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        let mut bytes = std::fs::read(&dusk).unwrap();
        bytes.extend_from_slice(&[0, 0, 0, 12, b'f', b'r', b'e', b'e', 1, 2, 3, 6]);
        std::fs::write(&own, bytes).unwrap();
        let name = crate::wallpaper_picture::keep_any(&own).unwrap();
        let a = AppearanceSettings { background: Background::Picture, picture: name.clone(), ..Default::default() };
        let playing = Motion { playing: true, ..MOVING };
        let started = std::time::Instant::now();
        let at = move |w: &mut Wallpaper, motion: Motion| {
            frame(&ctx, started.elapsed().as_secs_f64(), true, |p| w.paint(p, rect, &a, motion));
            std::thread::sleep(Duration::from_millis(16));
            w.covers(&a)
        };
        let mut wallpaper = Wallpaper::default();
        // Until it plays, a busy computer reading it in its own time.
        let until = std::time::Instant::now() + Duration::from_secs(20);
        let plays = |w: &Wallpaper| w.picture.as_ref().is_some_and(|p| p.live.as_ref().is_some_and(|l| l.is_open() && l.at() > 0.1));
        while !(at(&mut wallpaper, MOVING) && plays(&wallpaper)) {
            assert!(std::time::Instant::now() < until, "it never played");
        }
        for _ in 0..12 {
            assert!(at(&mut wallpaper, MOVING), "all there, it stays so");
        }
        // VRChat starts: the picture stays, whatever time passes, and the decoder goes (sooner than in the app, here).
        wallpaper.picture.as_ref().unwrap().live.as_ref().unwrap().close_after(Duration::from_millis(300));
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while plays(&wallpaper) && std::time::Instant::now() < until {
            assert!(at(&mut wallpaper, playing), "its picture never leaves the screen");
        }
        let p = wallpaper.picture.as_ref().unwrap();
        assert!(!p.live.as_ref().unwrap().is_open());
        let stood_at = p.at.unwrap();
        assert!(stood_at > 0.0);
        // A window opened meanwhile.
        let mut other = Wallpaper::default();
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while !at(&mut other, playing) && std::time::Instant::now() < until {}
        assert_eq!(other.picture.as_ref().unwrap().at, Some(stood_at), "the last picture shown, not the video's first");
        crate::wallpaper_picture::forget(&name, "");
    }

    /// Row 10: the menus' Best look plays a video of the person's own for as long as a menu is up, and the next opening goes on from there.
    #[cfg(windows)]
    #[test]
    fn best_look_plays_a_video_of_one_s_own_behind_the_menus() {
        let dusk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/testdata/dusk-320x180-2s.mp4");
        let name = crate::wallpaper_picture::keep_any(&dusk).unwrap();
        let a = AppearanceSettings { background: Background::Picture, picture: name, ..Default::default() };
        let Ok(mut opening) = Opening::new(&a, orbiters_ui::glow::Mood::Idle, [352, 222], 1.0) else { return };
        opening.keep_moving(true);
        assert!(opening.still_moves());
        // Until `different` pictures were seen, whatever time a busy computer takes over them.
        let play = |opening: &mut Opening, different: usize| {
            let began = std::time::Instant::now();
            let mut pictures = std::collections::HashSet::new();
            while pictures.len() < different {
                assert!(began.elapsed() < Duration::from_secs(20), "it plays: {} different pictures", pictures.len());
                let (still, came_in) = opening.next(began.elapsed().as_secs_f64()).unwrap();
                assert!(came_in, "there from the first frame on");
                pictures.insert({
                    use std::hash::{Hash, Hasher};
                    let mut h = std::hash::DefaultHasher::new();
                    still.rgba.hash(&mut h);
                    h.finish()
                });
                std::thread::sleep(Duration::from_millis(25));
            }
        };
        play(&mut opening, 12);
        let at = opening.wallpaper.picture.as_ref().unwrap().at;
        opening.restart(&a, [352, 222], 1.0);
        assert!(opening.wallpaper.picture.is_some() && opening.wallpaper.picture.as_ref().unwrap().at == at, "the next page's goes on from there");
        play(&mut opening, 6);
    }

    /// Batch 1232: a video of one's own plays behind the pages while the window moves (its pictures reach the screen), and
    /// stops giving pictures once the window rests.
    #[cfg(windows)]
    #[test]
    fn a_video_background_plays_while_the_window_moves_and_stops_at_rest() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let dusk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/testdata/dusk-320x180-2s.mp4");
        let name = crate::wallpaper_picture::keep_any(&dusk).unwrap();
        let a = AppearanceSettings { background: Background::Picture, picture: name, ..Default::default() };
        let mut w = Wallpaper::default();
        let mut t = 0.0;
        let mut run = |w: &mut Wallpaper, motion: Motion, seconds: f64| {
            let until = std::time::Instant::now() + Duration::from_secs_f64(seconds);
            while std::time::Instant::now() < until {
                t += 1.0 / 30.0;
                frame(&ctx, t, motion.focused, |p| w.paint(p, rect, &a, motion));
                std::thread::sleep(Duration::from_millis(33));
            }
        };
        let taken = |w: &Wallpaper| w.picture.as_ref().and_then(|p| p.live.as_ref()).map_or(0, |l| l.taken());
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while taken(&w) < 8 {
            assert!(std::time::Instant::now() < until, "it plays while the window moves: {} pictures", taken(&w));
            run(&mut w, MOVING, 0.1);
        }
        assert!(w.picture.as_ref().unwrap().texture.is_some(), "its first picture is shown");
        run(&mut w, Motion { resting: true, ..MOVING }, 0.7);
        let rested = taken(&w);
        run(&mut w, Motion { resting: true, ..MOVING }, 0.5);
        assert_eq!(taken(&w), rested, "no picture at rest");
        drop(w);
        theme::set_over_background(false);
    }

    /// The whole contract of the frames it asks for: at most thirty a second while it moves, none once it may not.
    #[test]
    fn it_asks_for_frames_at_its_rate_while_it_moves_and_for_none_at_rest() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let mut w = Wallpaper::default();
        let b = Backdrop::of(Scene::AeroShards2);
        let mut t = 0.0;
        let mut go = |w: &mut Wallpaper, motion: Motion, seconds: f64| {
            let mut last = (false, Duration::MAX);
            for _ in 0..(seconds * 60.0) as usize {
                t += 1.0 / 60.0;
                last = frame(&ctx, t, motion.focused, |p| w.paint_as(p, rect, b, 0.0, motion));
            }
            last
        };
        let (running, delay) = go(&mut w, MOVING, 2.0);
        // Its own rate (Aero Shards 2: 20 a second), never more than 30 for any scene.
        let period = Duration::from_secs_f64(1.0 / b.scene.fps());
        assert!(running && delay <= period + Duration::from_millis(2) && delay >= period.mul_f64(0.6), "{delay:?}");
        assert!(Scene::ALL.iter().all(|s| s.fps() <= 30.0));
        let moved = w.stage.moved().unwrap();
        assert!((1.0..2.05).contains(&moved), "{moved}");
        // It eases to rest, then asks for nothing.
        let (running, delay) = go(&mut w, Motion { resting: true, ..MOVING }, 4.0);
        assert!(!running && delay > Duration::from_secs(1), "{delay:?}");
        for stop in [Motion { focused: false, ..MOVING }, Motion { playing: true, ..MOVING }, Motion { reduced: true, ..MOVING }] {
            go(&mut w, MOVING, 1.0);
            let before = w.stage.moved().unwrap();
            let (running, delay) = go(&mut w, stop, 0.5);
            assert!(!running && delay > Duration::from_secs(1), "{stop:?} {delay:?}");
            assert_eq!(w.stage.moved().unwrap(), before, "{stop:?}: it stands where it was");
        }
        // No background asks for nothing either.
        let (running, delay) = frame(&ctx, 100.0, true, |p| w.paint_as(p, rect, Backdrop::of(Scene::None), 0.0, MOVING));
        assert!(!running, "{delay:?}");
        for k in 0..60 {
            frame(&ctx, 100.0 + k as f64 / 30.0, true, |p| w.paint_as(p, rect, Backdrop::of(Scene::None), 0.0, MOVING));
        }
        let (running, delay) = frame(&ctx, 103.0, true, |p| w.paint_as(p, rect, Backdrop::of(Scene::None), 0.0, MOVING));
        assert!(!running && delay > Duration::from_secs(1), "{delay:?}");
        theme::set_over_background(false);
    }
}
