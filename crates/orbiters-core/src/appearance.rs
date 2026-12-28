//! How Orbiters - N4N0 looks (Settings, Appearance): colours, font, size and background. Kept with the other settings, per
//! computer. Read tolerantly, as every setting is: a value a newer version wrote that this one does not know gets its
//! default, the others stay.

use serde::{Deserialize, Serialize};

/// What [`AppearanceSettings::version`] says now: raised when a field changes meaning or a default changes, never when one is added.
/// 2 (2026-12-08): Orbiters N4N0's look is Nunito over Pattern waves in the accent's green; settings of 1 still at 1's look are
/// taken to it once (`settings::migrate_fields`), any other choice stays.
pub const VERSION: u32 = 2;

/// The font of Orbiters N4N0's own look (Enzo, 2026-12-08: "make the Nunito font, with the 'Pattern waves' background with green
/// background colors be the default theme of orbiters N4N0"). An empty font is Orbiters' own face, a choice like any other.
pub const DEFAULT_FONT: &str = "nunito";
/// Its background, in the app's accent: Orbiters green unless another accent is chosen.
pub const DEFAULT_BACKGROUND: Background = Background::PatternWaves;
pub const DEFAULT_BACKGROUND_COLORS: BackgroundColors = BackgroundColors::Accent;

/// Orbiters green.
pub const ACCENT: [u8; 3] = [0x00, 0xda, 0x6d];

/// What the surfaces' greys lean to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tint {
    #[default]
    Zinc,
    Graphite,
    Slate,
    Moss,
    Stone,
    Plum,
    Black,
}

/// The window's size of everything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceSize {
    Small,
    #[default]
    Default,
    Large,
}

impl InterfaceSize {
    pub const ALL: [InterfaceSize; 3] = [InterfaceSize::Small, InterfaceSize::Default, InterfaceSize::Large];

    pub fn zoom(self) -> f32 {
        match self {
            InterfaceSize::Small => 0.9,
            InterfaceSize::Default => 1.0,
            InterfaceSize::Large => 1.15,
        }
    }
}

/// What lies behind the window's pages: the backgrounds of orbiters.cc's profiles, by the website's ids, or a picture of the
/// person's own ([`AppearanceSettings::picture`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Background {
    #[default]
    None,
    /// Aero Shards 1, the first one.
    AeroShards,
    /// Aero Shards 2, react-bits' current one (batch 1129 E round 3: both are offered).
    #[serde(rename = "aero-shards-2")]
    AeroShards2,
    NeonGlyphs,
    Grainient,
    GradientWaves,
    PatternWaves,
    GradientAscii,
    LeafShadow,
    /// Knitted wool through a macro lens (batch 1232).
    WoolStitches,
    // Orbiters' own that answer the pointer (batch 1260).
    SheddingMoon,
    LanternHill,
    RingedGiant,
    KoiPond,
    RainOnGlass,
    DottedNebula,
    /// The person's own picture, kept in [`crate::paths::backgrounds_dir`].
    Picture,
    /// None: the window shows the desktop behind it ([`SeeThrough`]).
    SeeThrough,
}

/// How the desktop is seen through the window, in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SeeThrough {
    /// How strong the blur over it, of those the system has.
    pub blur: u8,
    /// How much darker than words need.
    pub darkness: u8,
}

impl Default for SeeThrough {
    fn default() -> Self {
        Self { blur: 50, darkness: 0 }
    }
}

/// How a background is drawn, whichever it is, the person's own picture or video too (batch 1260).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackgroundStyle {
    #[default]
    Normal,
    PixelArt,
    Ascii,
}

/// How big the pixels or the characters of a [`BackgroundStyle`] are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackgroundGrain {
    Small,
    #[default]
    Medium,
    Large,
}

/// The colours a background is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundColors {
    /// The website's own for it.
    #[default]
    Own,
    /// From the app's accent.
    Accent,
    // The website's palettes.
    Aurora,
    Ember,
    Lagoon,
    Daydream,
}

/// How the window is drawn altogether (batch 1247).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowTheme {
    #[default]
    Normal,
    /// N4N0's one-colour terminal, as the panels around VRChat's menus have it ([`crate::settings::MenuLook::Retro`]).
    Retro,
    /// Big square pixels, in the person's own colours (batch 1260).
    PixelArt,
    /// Characters, in the person's own colours.
    Ascii,
}

/// How the N4N0 mark appears, and answers the pointer (batch 1261; drawn by `orbiters_ui::n4n0_logo`, by the same ids).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogoAnimation {
    Departures,
    CityBlock,
    InOneGo,
    #[default]
    Typed,
}

impl LogoAnimation {
    /// As it is written.
    pub const fn id(self) -> &'static str {
        match self {
            LogoAnimation::Departures => "departures",
            LogoAnimation::CityBlock => "city_block",
            LogoAnimation::InOneGo => "in_one_go",
            LogoAnimation::Typed => "typed",
        }
    }
}

/// The corners of what the window draws, by the website's ids (`CornerStylePicker.jsx`). The window's own have been the
/// website's squircles all along, so that is what they are unless others are chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corners {
    Rounded,
    #[default]
    Squircle,
    Bevel,
    Rabbet,
    Sharp,
}

impl Corners {
    /// In the website's order.
    pub const ALL: [Corners; 5] = [Corners::Rounded, Corners::Squircle, Corners::Bevel, Corners::Rabbet, Corners::Sharp];
}

/// What a card, a button or a whole frame is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    /// As the window was drawn at first: a dark wash.
    #[default]
    Transparent,
    /// Nothing shines through.
    Plain,
    /// What is behind shines through, blurred.
    Translucent,
    /// A body of glass: what is behind is bent at its edge too, and its rim catches the light.
    Glass,
}

impl Fill {
    pub const ALL: [Fill; 4] = [Fill::Transparent, Fill::Plain, Fill::Translucent, Fill::Glass];
    /// What frames and elements are of unless chosen otherwise (batch 1260: translucent both).
    pub const FRAMES: Fill = Fill::Translucent;
    pub const ELEMENTS: Fill = Fill::Translucent;
}

/// The retro theme's colour unless another is chosen (the one of the panels around VRChat's menus).
pub const RETRO_COLOR: [u8; 3] = [0x2b, 0xe3, 0x6a];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub version: u32,
    pub tint: Tint,
    pub accent: [u8; 3],
    /// The interface's font: empty, Orbiters' own face; a bundled font's id ([`DEFAULT_FONT`] by default); `installed:` and a family on
    /// this computer.
    pub font: String,
    pub size: InterfaceSize,
    pub background: Background,
    pub background_colors: BackgroundColors,
    /// `None` until chosen, as the theme's below: read it by [`Self::background_style`].
    pub background_style: Option<BackgroundStyle>,
    pub background_grain: BackgroundGrain,
    /// An animated background moves (it stands still otherwise, as with reduced motion).
    pub animate: bool,
    /// It moves while VRChat or SteamVR runs too.
    pub animate_while_playing: bool,
    /// The person's own picture or video for [`Background::Picture`]: the name of its copy in [`crate::paths::backgrounds_dir`]
    /// ([`is_kept_name`]); empty, none chosen.
    pub picture: String,
    /// The filter and the blur laid over it (batch 1232).
    pub custom: CustomLook,
    pub see_through: SeeThrough,
    // Batch 1247. Each is `None` until the person chooses: what an update makes the usual one then reaches who never chose, and
    // nobody else. Read them by the functions of the same names.
    pub theme: Option<WindowTheme>,
    pub retro_color: Option<[u8; 3]>,
    /// The retro theme leaves pictures in their colours.
    pub retro_pictures: Option<bool>,
    pub corners: Option<Corners>,
    /// Of what lies on a page or in a frame: cards, rows, buttons, fields, chips.
    pub elements: Option<Fill>,
    /// Of the windows over a page, the friends at the right, the automation elements at the left, a project's side.
    pub frames: Option<Fill>,
    /// What glass is like, where one of the two is of it (batch 1260).
    pub glass: GlassLook,
    /// The N4N0 mark's animation (batch 1261), `None` until chosen: read it by [`Self::logo`].
    pub logo: Option<LogoAnimation>,
}

/// What glass is like, each in percent of what it is by itself ([`GlassLook::USUAL`]). Words are readable on it whatever is chosen
/// (`orbiters_ui::glass` holds its brightness).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlassLook {
    /// How blurred what is behind is.
    pub blur: u8,
    /// How far its edge bends what is behind.
    pub refraction: u8,
    /// The light on its edge.
    pub edge_light: u8,
    /// How much of the surfaces' own colour is in it.
    pub tint: u8,
    /// How strongly the colours behind come through.
    pub saturation: u8,
}

impl GlassLook {
    /// As the app is drawn.
    pub const USUAL: GlassLook = GlassLook { blur: 100, refraction: 100, edge_light: 100, tint: 100, saturation: 100 };
    /// The least blur: what is behind is never as sharp as the words over it.
    pub const LEAST_BLUR: u8 = 20;
    pub const MOST: u8 = 200;
    pub const MOST_BLUR: u8 = 150;

    /// Its values in their ranges (a hand-edited file's included).
    pub fn bounded(self) -> Self {
        let most = |v: u8| v.min(Self::MOST);
        Self { blur: self.blur.clamp(Self::LEAST_BLUR, Self::MOST_BLUR), refraction: most(self.refraction), edge_light: most(self.edge_light), tint: most(self.tint), saturation: most(self.saturation) }
    }
}

impl Default for GlassLook {
    fn default() -> Self {
        Self::USUAL
    }
}

/// A blur over the person's own picture or video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CustomBlur {
    #[default]
    Off,
    Gaussian,
    /// A lens's: each point spread over the lens's shape, bright ones the most.
    Lens,
    /// Along a line, as a camera moving sideways.
    Directional,
}

/// The shape of a lens's opening, which out-of-focus highlights take (batch 1232).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LensShape {
    #[default]
    Round,
    Hexagon,
    Pentagon,
    Octagon,
    Star,
}

impl LensShape {
    pub const ALL: [LensShape; 5] = [LensShape::Round, LensShape::Hexagon, LensShape::Pentagon, LensShape::Octagon, LensShape::Star];
}

/// The filter that dims the person's own picture or video, and its blur. Words stay readable whatever is chosen: the veil
/// every background has is worked out over what the filter leaves (`orbiters_ui::background::under_filtered`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomLook {
    /// The filter's colour; none: the page's own dark, which at [`FILTER_OPACITY`] is the look a picture had before.
    pub filter_color: Option<[u8; 3]>,
    /// 0 to [`FILTER_MOST`].
    pub filter_opacity: f32,
    pub blur: CustomBlur,
    /// 0 to 1.
    pub blur_amount: f32,
    /// A lens blur's shape.
    pub lens_shape: LensShape,
    /// How fast a video plays: seconds of it in one, [`SPEEDS`]' least to its most.
    pub speed: f32,
    /// Rain runs down a pane before it (batch 1260).
    pub rain: bool,
}

/// The speeds a video of the person's own may play at behind the pages.
pub const SPEEDS: std::ops::RangeInclusive<f32> = 0.25..=2.0;

/// The filter's opacity unless another is chosen: the picture's presence before there was a filter (70 %).
pub const FILTER_OPACITY: f32 = 0.3;
/// The most it may hide: something of the picture always shows.
pub const FILTER_MOST: f32 = 0.95;

impl Default for CustomLook {
    fn default() -> Self {
        Self { filter_color: None, filter_opacity: FILTER_OPACITY, blur: CustomBlur::Off, blur_amount: 0.4, lens_shape: LensShape::Round, speed: 1.0, rain: false }
    }
}

impl CustomLook {
    /// Its values in their ranges (a hand-edited file's included).
    pub fn bounded(mut self) -> Self {
        let ok = |v: f32, most: f32, or: f32| if v.is_finite() { v.clamp(0.0, most) } else { or };
        self.filter_opacity = ok(self.filter_opacity, FILTER_MOST, FILTER_OPACITY);
        self.blur_amount = ok(self.blur_amount, 1.0, 0.4);
        self.speed = if self.speed.is_finite() { self.speed.clamp(*SPEEDS.start(), *SPEEDS.end()) } else { 1.0 };
        self
    }

    /// Whether a blur is drawn.
    pub fn blurs(&self) -> bool {
        self.blur != CustomBlur::Off && self.blur_amount > 0.0
    }
}

/// The videos a person may pick for the background (what the system's own decoders play: Media Foundation on Windows,
/// AVFoundation on a Mac).
pub const VIDEO_KINDS: [&str; 6] = ["mp4", "m4v", "mov", "webm", "mkv", "wmv"];

/// Whether `name` is one this app gives a video it keeps: hexadecimal, then one of [`VIDEO_KINDS`].
pub fn is_video_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ext)| VIDEO_KINDS.contains(&ext) && is_kept_stem(stem))
}

/// Whether `name` is a picture or a video this app keeps.
pub fn is_kept_name(name: &str) -> bool {
    is_picture_name(name) || is_video_name(name)
}

fn is_kept_stem(stem: &str) -> bool {
    (8..=64).contains(&stem.len()) && stem.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Whether `name` is one this app gives a picture it keeps: hexadecimal, then `.jpg`. Nothing else is read from the settings
/// (a hand-edited path never leads out of the folder).
pub fn is_picture_name(name: &str) -> bool {
    name.strip_suffix(".jpg").is_some_and(is_kept_stem)
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            version: VERSION,
            tint: Tint::Zinc,
            accent: ACCENT,
            font: DEFAULT_FONT.to_string(),
            size: InterfaceSize::Default,
            background: DEFAULT_BACKGROUND,
            background_colors: DEFAULT_BACKGROUND_COLORS,
            see_through: SeeThrough::default(),
            background_style: None,
            background_grain: BackgroundGrain::Medium,
            animate: true,
            animate_while_playing: false,
            picture: String::new(),
            custom: CustomLook::default(),
            theme: None,
            retro_color: None,
            retro_pictures: None,
            corners: None,
            elements: None,
            frames: None,
            glass: GlassLook::USUAL,
            logo: None,
        }
    }
}

impl AppearanceSettings {
    pub fn theme(&self) -> WindowTheme {
        self.theme.unwrap_or_default()
    }

    /// The one chosen; the theme's until then.
    pub fn background_style(&self) -> BackgroundStyle {
        self.background_style.unwrap_or(match self.theme() {
            WindowTheme::PixelArt => BackgroundStyle::PixelArt,
            WindowTheme::Ascii => BackgroundStyle::Ascii,
            WindowTheme::Normal | WindowTheme::Retro => BackgroundStyle::Normal,
        })
    }

    pub fn retro_color(&self) -> [u8; 3] {
        self.retro_color.unwrap_or(RETRO_COLOR)
    }

    pub fn retro_pictures(&self) -> bool {
        self.retro_pictures.unwrap_or(false)
    }

    pub fn logo(&self) -> LogoAnimation {
        self.logo.unwrap_or_default()
    }

    pub fn corners(&self) -> Corners {
        self.corners.unwrap_or_default()
    }

    pub fn elements(&self) -> Fill {
        self.elements.unwrap_or(Fill::ELEMENTS)
    }

    pub fn frames(&self) -> Fill {
        self.frames.unwrap_or(Fill::FRAMES)
    }

    /// Something is drawn of glass.
    pub fn has_glass(&self) -> bool {
        self.theme() == WindowTheme::Normal && (self.elements() == Fill::Glass || self.frames() == Fill::Glass)
    }

    /// Orbiters' own look, whatever the switches about motion say.
    pub fn is_orbiters(&self) -> bool {
        let d = Self::default();
        let drawn = |a: &Self| (a.theme(), a.corners(), a.elements(), a.frames(), a.glass);
        drawn(self) == drawn(&d)
            && self.tint == d.tint && self.accent == d.accent && self.font == d.font && self.size == d.size && self.background == d.background && self.background_colors == d.background_colors
            && self.background_style() == d.background_style()
    }

    /// Back to Orbiters' look; the switches about motion stay, and so do the picture kept and its filter, and the retro theme's
    /// colour (chosen again in one press).
    pub fn reset(&mut self) {
        *self = Self {
            animate: self.animate,
            animate_while_playing: self.animate_while_playing,
            picture: std::mem::take(&mut self.picture),
            custom: self.custom,
            retro_color: self.retro_color,
            retro_pictures: self.retro_pictures,
            logo: self.logo,
            ..Self::default()
        };
    }

    /// The picture or video to show behind the pages: its name, while it is the background chosen and a name this app gives.
    pub fn shown_picture(&self) -> Option<&str> {
        (self.background == Background::Picture && is_kept_name(&self.picture)).then_some(self.picture.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1232: the filter and blur are read back as written, a hand-edited one is brought into its ranges, settings
    /// of before read as the look a picture had (the page's dark at 30 %, no blur), and a reset keeps them with the picture.
    #[test]
    fn a_custom_look_is_kept_bounded_and_settings_of_before_read_as_before() {
        let (old, dropped) = crate::json_lenient::<crate::settings::Settings>(r#"{ "appearance": { "background": "picture", "picture": "0123abcd.jpg" } }"#);
        assert!(dropped.is_empty(), "{dropped:?}");
        assert_eq!(old.appearance.custom, CustomLook::default());
        assert_eq!((old.appearance.custom.filter_color, old.appearance.custom.filter_opacity, old.appearance.custom.blurs()), (None, 0.3, false));
        let (read, _) = crate::json_lenient::<crate::settings::Settings>(
            r#"{ "appearance": { "custom": { "filter_color": [10, 20, 30], "filter_opacity": 4.0, "blur": "lens", "blur_amount": -1.0, "lens_shape": "star" } } }"#,
        );
        let c = read.appearance.custom;
        assert_eq!((c.filter_color, c.blur, c.lens_shape), (Some([10, 20, 30]), CustomBlur::Lens, LensShape::Star));
        let b = c.bounded();
        assert_eq!((b.filter_opacity, b.blur_amount, b.blurs()), (FILTER_MOST, 0.0, false));
        let nan = CustomLook { filter_opacity: f32::NAN, blur_amount: f32::INFINITY, ..c }.bounded();
        assert_eq!((nan.filter_opacity, nan.blur_amount), (FILTER_OPACITY, 0.4));
        // The speed of a video (batch 1235): 1 for settings of before, between a quarter and twice whatever is written.
        assert_eq!((c.speed, nan.speed), (1.0, 1.0));
        assert_eq!([0.0, 0.5, 9.0, f32::NAN].map(|speed| CustomLook { speed, ..c }.bounded().speed), [0.25, 0.5, 2.0, 1.0]);
        let json = serde_json::to_string(&c).unwrap();
        assert!(json.contains(r#""blur":"lens""#) && json.contains(r#""lens_shape":"star""#), "{json}");
        let mut a = AppearanceSettings { background: Background::WoolStitches, picture: "0123abcd.mp4".into(), custom: c, ..Default::default() };
        a.reset();
        assert_eq!((a.custom, a.picture.as_str(), a.background), (c, "0123abcd.mp4", AppearanceSettings::default().background));
    }

    /// Batch 1260: settings of before draw their background as it is; a style is read by its name, is no longer Orbiters' own
    /// look, and goes with a reset; rain over one's own picture stays with the picture.
    #[test]
    fn a_background_s_style_is_kept_and_goes_with_a_reset() {
        let (old, _) = crate::json_lenient::<crate::settings::Settings>(r#"{ "appearance": { "background": "grainient" } }"#);
        assert_eq!((old.appearance.background_style(), old.appearance.custom.rain), (BackgroundStyle::Normal, false));
        let (read, dropped) = crate::json_lenient::<crate::settings::Settings>(
            r#"{ "appearance": { "background": "koi-pond", "background_style": "pixel-art", "background_grain": "huge", "custom": { "rain": true } } }"#,
        );
        let mut a = read.appearance;
        assert_eq!((a.background, a.background_style(), a.background_grain), (Background::KoiPond, BackgroundStyle::PixelArt, BackgroundGrain::Medium));
        assert_eq!(dropped.len(), 1, "only the size it does not know: {dropped:?}");
        let styled = AppearanceSettings { background_style: Some(BackgroundStyle::Ascii), ..Default::default() };
        assert!(!styled.is_orbiters());
        // Until one is chosen it is the theme's; one that was chosen stays, whatever the theme.
        let themed = |style| AppearanceSettings { theme: Some(WindowTheme::PixelArt), background_style: style, ..Default::default() }.background_style();
        assert_eq!((themed(None), themed(Some(BackgroundStyle::Normal))), (BackgroundStyle::PixelArt, BackgroundStyle::Normal));
        a.reset();
        assert!(a.is_orbiters() && a.custom.rain);
    }

    /// Batch 1232: a kept video is shown like a picture; anything else, a path or a capital letter, never.
    #[test]
    fn videos_kept_by_the_app_are_shown_and_nothing_else_is() {
        for name in ["0123abcd.mp4", "0123abcd.webm", "0123abcd.mov", "0123abcd.mkv", "0123abcd.m4v", "0123abcd.wmv"] {
            assert!(is_video_name(name) && is_kept_name(name) && !is_picture_name(name), "{name}");
            let a = AppearanceSettings { background: Background::Picture, picture: name.into(), ..Default::default() };
            assert_eq!(a.shown_picture(), Some(name));
        }
        for name in ["0123abcd.avi", "0123ABCD.mp4", "../0123abcd.mp4", "abc.mp4", "0123abcd.mp4.jpg2", "0123abcd"] {
            assert!(!is_kept_name(name), "{name}");
        }
        assert!(is_kept_name("0123abcd.jpg"));
    }

    #[test]
    fn what_a_newer_version_wrote_is_read_for_what_it_is_worth() {
        let (read, dropped) = crate::json_lenient::<crate::settings::Settings>(
            r##"{ "appearance": { "version": 9, "tint": "opal", "accent": [183, 138, 255], "font": "nunito", "background": "aero-shards", "stars": 3 } }"##,
        );
        let a = &read.appearance;
        assert_eq!((a.tint, a.accent, a.font.as_str(), a.background), (Tint::Zinc, [183, 138, 255], "nunito", Background::AeroShards));
        assert_eq!(dropped.len(), 1, "only the tint it does not know: {dropped:?}");
        // Settings of before: Orbiters' own look.
        let (old, dropped) = crate::json_lenient::<crate::settings::Settings>("{}");
        assert!(dropped.is_empty() && old.appearance == AppearanceSettings::default() && old.appearance.is_orbiters());
    }

    /// The person's own picture: by the website's ids the new scene and the picture are read, and only a name this app gives
    /// is ever looked for (batch 1129 E3).
    #[test]
    fn a_picture_of_ones_own_is_a_name_of_ours_and_nothing_else() {
        let (read, dropped) = crate::json_lenient::<crate::settings::Settings>(r#"{ "appearance": { "background": "picture", "picture": "0123456789abcdef.jpg" } }"#);
        assert!(dropped.is_empty(), "{dropped:?}");
        assert_eq!(read.appearance.shown_picture(), Some("0123456789abcdef.jpg"));
        let (neon, _) = crate::json_lenient::<crate::settings::Settings>(r#"{ "appearance": { "background": "neon-glyphs" } }"#);
        assert_eq!(neon.appearance.background, Background::NeonGlyphs);
        // Both Aero Shards, by the website's ids (round 3).
        for (id, b) in [("aero-shards", Background::AeroShards), ("aero-shards-2", Background::AeroShards2)] {
            let (read, dropped) = crate::json_lenient::<crate::settings::Settings>(&format!(r#"{{ "appearance": {{ "background": "{id}" }} }}"#));
            assert!(dropped.is_empty() && read.appearance.background == b, "{id}: {dropped:?}");
            assert_eq!(serde_json::to_value(b).unwrap(), serde_json::json!(id));
        }
        for bad in ["", r"..\0123456789abcdef.jpg","../0123456789abcdef.jpg", "C:/x/0123456789abcdef.jpg", "0123456789ABCDEF.jpg", "0123456789abcdef.png", "abc.jpg", "0123456789abcdef.jpg.exe"] {
            assert!(!is_picture_name(bad), "{bad}");
            let a = AppearanceSettings { background: Background::Picture, picture: bad.into(), ..Default::default() };
            assert_eq!(a.shown_picture(), None, "{bad}");
        }
        // Another background chosen: none shown, the picture kept for later.
        let mut a = AppearanceSettings { background: Background::NeonGlyphs, picture: "0123456789abcdef.jpg".into(), ..Default::default() };
        assert_eq!(a.shown_picture(), None);
        a.reset();
        assert_eq!((a.background, a.picture.as_str()), (DEFAULT_BACKGROUND, "0123456789abcdef.jpg"));
    }

    /// Batches 1247 and 1260: who never chose gets translucent frames and elements and everything else as it was, and is told apart from who chose the same;
    /// a choice an update brings is kept as chosen, one a newer version wrote is dropped alone.
    #[test]
    fn who_never_chose_how_frames_are_drawn_gets_the_usual_ones_and_a_choice_stays() {
        let read = |json: &str| crate::json_lenient::<crate::settings::Settings>(json);
        let (old, dropped) = read(r##"{ "appearance": { "version": 2, "tint": "plum", "accent": [183, 138, 255] } }"##);
        let a = old.appearance;
        assert!(dropped.is_empty(), "{dropped:?}");
        assert_eq!((a.theme(), a.corners(), a.elements(), a.frames()), (WindowTheme::Normal, Corners::Squircle, Fill::Translucent, Fill::Translucent));
        assert_eq!((a.theme, a.corners, a.elements, a.frames, a.tint), (None, None, None, None, Tint::Plum));
        let (mine, dropped) = read(r##"{ "appearance": { "frames": "transparent", "elements": "aerogel", "corners": "rabbet", "theme": "retro", "retro_color": [1, 2, 3] } }"##);
        let mut a = mine.appearance;
        assert_eq!(dropped.len(), 1, "only the elements it does not know: {dropped:?}");
        assert_eq!((a.frames, a.elements, a.corners, a.theme, a.retro_color()), (Some(Fill::Transparent), None, Some(Corners::Rabbet), Some(WindowTheme::Retro), [1, 2, 3]));
        assert!(!a.is_orbiters());
        assert_eq!(serde_json::from_str::<AppearanceSettings>(&serde_json::to_string(&a).unwrap()).unwrap(), a);
        a.reset();
        assert!(a.is_orbiters() && a.frames() == Fill::Translucent && a.elements() == Fill::Translucent && a.retro_color() == [1, 2, 3]);
        // Translucent chosen by hand is Orbiters' look all the same; what was usual before stays with who chose it.
        assert!(AppearanceSettings { frames: Some(Fill::Translucent), ..Default::default() }.is_orbiters());
        for (json, frames, elements) in [(r#"{ "appearance": { "frames": "glass" } }"#, Fill::Glass, Fill::Translucent), (r#"{ "appearance": { "elements": "transparent" } }"#, Fill::Translucent, Fill::Transparent)] {
            let a = read(json).0.appearance;
            assert_eq!((a.frames(), a.elements(), a.is_orbiters()), (frames, elements, false));
        }
        assert!(!AppearanceSettings { frames: Some(Fill::Plain), ..Default::default() }.is_orbiters());
        // What glass is like: as ever for who has none of it in their file, held in its range, and gone with a reset.
        assert_eq!(a.glass, GlassLook::USUAL);
        let (mut mine, _) = read(r#"{ "appearance": { "frames": "glass", "glass": { "blur": 3, "refraction": 250 } } }"#);
        assert_eq!(mine.appearance.glass.bounded(), GlassLook { blur: GlassLook::LEAST_BLUR, refraction: GlassLook::MOST, ..GlassLook::USUAL });
        assert!(mine.appearance.has_glass() && !mine.appearance.is_orbiters());
        mine.appearance.reset();
        assert!(mine.appearance.is_orbiters());
    }

    /// Batch 1261: Typed until another is chosen and for one this version does not know; a choice is written by its id, and is no part of
    /// the colours and shapes a reset puts back.
    #[test]
    fn the_logo_is_typed_until_another_is_chosen() {
        let read = |json: &str| crate::json_lenient::<crate::settings::Settings>(json);
        let (old, dropped) = read(r#"{ "appearance": { "version": 2 } }"#);
        assert!(dropped.is_empty());
        assert_eq!((old.appearance.logo, old.appearance.logo()), (None, LogoAnimation::Typed));
        let (newer, dropped) = read(r#"{ "appearance": { "logo": "origami", "frames": "plain" } }"#);
        assert_eq!((newer.appearance.logo(), newer.appearance.frames, dropped.len()), (LogoAnimation::Typed, Some(Fill::Plain), 1));
        for logo in [LogoAnimation::Departures, LogoAnimation::CityBlock, LogoAnimation::InOneGo, LogoAnimation::Typed] {
            let mut a = AppearanceSettings { logo: Some(logo), ..Default::default() };
            let text = serde_json::to_string(&a).unwrap();
            assert!(text.contains(&format!(r#""logo":"{}""#, logo.id())), "{text}");
            assert_eq!(serde_json::from_str::<AppearanceSettings>(&text).unwrap(), a);
            assert!(a.is_orbiters());
            a.reset();
            assert_eq!(a.logo(), logo);
        }
    }

    #[test]
    fn it_is_saved_and_read_back_and_reset_at_once() {
        let mut a = AppearanceSettings { tint: Tint::Plum, accent: [1, 2, 3], font: "installed:Comic Sans MS".into(), size: InterfaceSize::Large, background: Background::LeafShadow, background_colors: BackgroundColors::Ember, animate: false, animate_while_playing: true, ..Default::default() };
        let text = serde_json::to_string(&a).unwrap();
        assert!(text.contains("\"leaf-shadow\""), "the website's id: {text}");
        assert_eq!(serde_json::from_str::<AppearanceSettings>(&text).unwrap(), a);
        a.reset();
        assert!(a.is_orbiters() && !a.animate && a.animate_while_playing);
    }
}
