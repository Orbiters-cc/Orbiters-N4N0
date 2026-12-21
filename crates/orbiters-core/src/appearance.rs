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
    /// The person's own picture, kept in [`crate::paths::backgrounds_dir`].
    Picture,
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
    /// An animated background moves (it stands still otherwise, as with reduced motion).
    pub animate: bool,
    /// It moves while VRChat or SteamVR runs too.
    pub animate_while_playing: bool,
    /// The person's own picture for [`Background::Picture`]: the name of its copy in [`crate::paths::backgrounds_dir`]
    /// ([`is_picture_name`]); empty, none chosen.
    pub picture: String,
}

/// Whether `name` is one this app gives a picture it keeps: hexadecimal, then `.jpg`. Nothing else is read from the settings
/// (a hand-edited path never leads out of the folder).
pub fn is_picture_name(name: &str) -> bool {
    name.strip_suffix(".jpg").is_some_and(|stem| (8..=64).contains(&stem.len()) && stem.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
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
            animate: true,
            animate_while_playing: false,
            picture: String::new(),
        }
    }
}

impl AppearanceSettings {
    /// Orbiters' own look, whatever the switches about motion say.
    pub fn is_orbiters(&self) -> bool {
        let d = Self::default();
        self.tint == d.tint && self.accent == d.accent && self.font == d.font && self.size == d.size && self.background == d.background && self.background_colors == d.background_colors
    }

    /// Back to Orbiters' look; the switches about motion stay, and so does the picture kept (it is chosen again in one press).
    pub fn reset(&mut self) {
        *self = Self { animate: self.animate, animate_while_playing: self.animate_while_playing, picture: std::mem::take(&mut self.picture), ..Self::default() };
    }

    /// The picture to show behind the pages: its name, while it is the background chosen and a name this app gives.
    pub fn shown_picture(&self) -> Option<&str> {
        (self.background == Background::Picture && is_picture_name(&self.picture)).then_some(self.picture.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
