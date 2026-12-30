//! Batch 1308: the card before the eyes while VRChat starts ([`crate::launching`]), everything in it made up.
//!
//! `--only b1308-cards`: in every language: `card-<state>-<lang>.png`. The headset's own view of the pictures is filmed by
//! `--world-bench <out> --waves` ([`crate::overlay::worlds`]).

use super::*;
use crate::launching::{self, Card, Part, Says};
use crate::overlay::Canvas;

pub(super) fn cards(out: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let long = "Made-up reason: another program on this computer holds what VRChat needs, and it has to be closed before VRChat can start."; // i18n: not shown (a made-up reason)
    let states = [
        ("starting", Says::Starting, None, None),
        ("loading", Says::Loading, Some("The Lighthouse at the End of a Rather Long Pier"), Some(Part::Hide)), // i18n: not shown (a made-up world)
        ("failed", Says::Failed(long.into()), None, Some(Part::Again)),
    ];
    for language in std::iter::once(orbiters_i18n::Language::En).chain(orbiters_i18n::Language::TRANSLATED) {
        orbiters_i18n::in_language(language, || -> anyhow::Result<()> {
            for (state, says, world, hover) in &states {
                let card = Card { id: 1, says: says.clone(), world: world.map(str::to_owned) };
                let tag = language.tag();
                let [w, h] = if card.failed() { launching::VR_FAILED_PX } else { launching::VR_PX };
                let mut canvas = Canvas::new(w, h);
                for _ in 0..2 {
                    canvas.paint(0.0, |p| launching::paint(p, Pos2::ZERO, launching::VR_S, crate::world_notice::GROUND, &card, *hover));
                }
                let path = out.join(format!("card-{state}-{tag}.png"));
                save_png(&path, &over_ground(canvas.pixels(), w, h))?;
                println!("{}", path.display());
            }
            Ok(())
        })?;
    }
    Ok(())
}
