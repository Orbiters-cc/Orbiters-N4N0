//! What a closing menu's effects look like (batch 1235): the shader, what draws it, and the small pictures of them in the settings of the window and
//! of the menus. How a menu closes with one in a headset is `overlay::closing`.

#[cfg(windows)]
mod dxbc;
#[cfg(windows)]
mod fireworks;
pub mod layout;
pub mod moves;
#[cfg(windows)]
pub mod preview;
#[cfg(windows)]
pub mod render;

use orbiters_core::settings::{ClosingEffect, MenuLook, OrbitSettings};
use orbiters_i18n::{mark, tr, tr_ctx};

/// What the graphics card, or its shaders' compiler, said against drawing them, for the log: the first of these words in it and its codes.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn refusal(words: &str) -> orbiters_core::app_log::Reason<'_> {
    // (wgpu's, Direct3D's and our own. The cause before where it came up.)
    const PHRASES: &[&str] = &[
        "No suitable graphics adapter found", "Unsupported features were requested", "is better than allowed", "ot enough memory", "Out of Memory", // i18n: not shown (matched, for the log)
        "device is lost", "D3DCompile error", "backend-specific code", "matching shader requirements", "Downlevel flags", // i18n: not shown (matched, for the log)
        "are required but not enabled", "Internal error", "create_compute_pipeline", "create_render_pipeline", "create_shader_module", // i18n: not shown (matched, for the log)
        "create_pipeline_layout", "D3D11CreateDevice", "CreateTexture2D", "cannot be made", "it stopped", // i18n: not shown (matched, for the log)
    ];
    orbiters_core::app_log::Reason { words, phrases: PHRASES }
}

/// Whether this system draws them: with Direct3D, which Windows has.
pub const DRAWN_HERE: bool = cfg!(windows);

pub const TITLE: &str = mark("Closing effect");
pub const WHY: &str = mark("What a menu does as it closes. It is closed at once, whatever you choose.");
/// Under VRChat's tab row, on the headset's page.
pub const HOW: &str = mark("Point at an effect to see it play.");
/// Instead of it with Reduce motion.
pub const STILL: &str = mark("Reduce motion is on: menus close without an effect.");
pub const COLOUR: &str = mark("The fire's colour");

/// How long each takes, in seconds. The menu is closed all the while.
pub const fn length(effect: ClosingEffect) -> f32 {
    match effect {
        ClosingEffect::None => 0.0,
        ClosingEffect::Fire | ClosingEffect::Dust => 0.8,
        ClosingEffect::Cells => 0.65,
        ClosingEffect::Bubbles | ClosingEffect::Planes | ClosingEffect::Peony | ClosingEffect::DragonEggs => orbiters_fireworks::LONGEST,
    }
}

/// The light of the effect chosen: the fire's own colour, and the menus' for the cells.
pub fn color_of(orbit: &OrbitSettings) -> [u8; 3] {
    match orbit.closing {
        ClosingEffect::Fire => orbit.closing_color,
        _ => menus_color(orbit),
    }
}

/// The menus' own colour.
pub fn menus_color(orbit: &OrbitSettings) -> [u8; 3] {
    if orbit.theme == MenuLook::Retro { orbit.retro_color } else { orbit.accent }
}

pub fn name(effect: ClosingEffect) -> &'static str {
    match effect {
        ClosingEffect::None => tr_ctx("closing effect", "None"),
        ClosingEffect::Fire => tr("Fire"),
        ClosingEffect::Dust => tr("Dust"),
        ClosingEffect::Cells => tr("Dissolve"),
        ClosingEffect::Bubbles => tr("Fireworks in bubbles"),
        ClosingEffect::Planes => tr("Paper planes"),
        ClosingEffect::Peony => tr("Peony"),
        ClosingEffect::DragonEggs => tr("Crackling dragon eggs"),
    }
}

pub fn says(effect: ClosingEffect) -> &'static str {
    match effect {
        ClosingEffect::None => tr("The menu disappears at once"),
        ClosingEffect::Fire => tr("It burns away, in the colour you like"),
        ClosingEffect::Dust => tr("It breaks into dust the wind takes"),
        ClosingEffect::Cells => tr("It comes apart in cells, in your menus' colour"),
        ClosingEffect::Bubbles => tr("Its tiles float up in soap bubbles, a small firework in each"),
        ClosingEffect::Planes => tr("Its tiles fold into paper planes that burst into little ones"),
        ClosingEffect::Peony => tr("Its tiles fly up around you and burst into round balls of sparks"),
        ClosingEffect::DragonEggs => tr("Its tiles rise, hang still and crackle into sparks"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 60355, 60363: "no fireworks, …". The cause and its codes are said, and never the rest (a card's name, a path).
    #[test]
    fn a_refusal_says_its_cause_and_codes_alone() {
        use orbiters_core::app_log::Plain as _;
        let compiler = "peony: In Device::create_compute_pipeline, label = 'work_sparks'\n  Internal error: FXC D3DCompile error (Mira's words (0x80004005)): C:\\Users\\Mira\\x.hlsl";
        assert_eq!(refusal(compiler).plain(), "D3DCompile error 0x80004005");
        assert_eq!(refusal("Limit 'max_buffer_size' value 9 is better than allowed 4").plain(), "is better than allowed");
        assert_eq!(refusal("Mira's card").plain(), "other words");
    }

    /// Each firework chosen is the one that plays: they are known by their place alone.
    #[test]
    fn each_firework_is_the_one_it_is_called() {
        let ids: Vec<_> = ClosingEffect::ALL.into_iter().filter_map(ClosingEffect::firework).map(|k| orbiters_fireworks::shown::closings()[k].id.as_str()).collect();
        assert_eq!(ids, ["fireworks-in-bubbles", "paper-planes", "peony", "crackle-eggs"]);
        assert_eq!(ids.len(), orbiters_fireworks::shown::closings().len(), "every one of them can be chosen");
    }
}

/// Where there are none to see: the names stand alone.
#[cfg(not(windows))]
pub mod preview {
    use orbiters_core::settings::ClosingEffect;
    use std::sync::Arc;
    use std::time::Instant;

    pub const SIZE: [f32; 2] = [352.0, 216.0];
    pub const HELD_FOR: std::time::Duration = std::time::Duration::from_secs(1);

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Colours {
        pub fire: [u8; 3],
        pub accent: [u8; 3],
    }

    #[derive(Default)]
    pub struct Previews;

    impl Previews {
        pub fn turn(&mut self, _: Instant, _: Option<ClosingEffect>, _: ClosingEffect, _: Colours, _: f32, _: bool) -> bool {
            false
        }
        pub fn picture(&self, _: ClosingEffect) -> Option<&Arc<egui::ColorImage>> {
            None
        }
        pub fn moving(&self) -> bool {
            false
        }
        pub fn holding(&self) -> bool {
            false
        }
        pub fn settled(&self) -> bool {
            true
        }
    }
}
