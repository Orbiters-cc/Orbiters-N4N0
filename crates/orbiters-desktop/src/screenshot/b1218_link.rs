//! Batch 1218 (owner 2026-12-16): the question to link the VRChat account played here, over the game
//! ([`crate::vrchat_link_ui`]), in every language: `vrchat-link-vr-<state>-<lang>.png` (the headset's picture) and
//! `vrchat-link-desk-<state>-<lang>.png` (over VRChat's window, at 1x). States: `plain` (with the account's picture),
//! `nopicture` (its fallback), `elsewhere` (another Orbiters account holds it), `failed` (a refused Yes), `busy` (Yes under way).
//! Made-up names and ids.

use super::orbit::avatar_portrait;
use super::over_ground;
use crate::overlay::Canvas;
use crate::parts::vrchat_link::{Offer, Said, Status};
use crate::vrchat_link_ui::{self as ui, LinkCard, Part};
use egui::{pos2, TextureOptions};
use orbiters_ui::offscreen::save_png;
use std::path::Path;

fn card(elsewhere: bool, said: Option<Said>, busy: bool, friends_on_claim: bool) -> LinkCard {
    let id = "usr_00000000-0000-4000-8000-0000000000a2";
    let status = Status {
        offer: Some(Offer { vrchat_id: id.into(), display_name: "Nova Alt".into(), image_url: "https://example.invalid/nova.png".into(), elsewhere, popup: true }),
        busy: busy.then(|| id.into()),
        about: said.as_ref().map(|_| id.into()),
        said,
        friends_on_claim,
        ..Default::default()
    };
    LinkCard::of(&status).expect("its popup is up")
}

pub(super) fn shots(out: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let states: [(&str, LinkCard, bool, Option<Part>); 6] = [
        ("plain", card(false, None, false, false), true, Some(Part::Yes)),
        ("nopicture", card(false, None, false, false), false, None),
        ("why", card(false, None, false, true), true, None),
        ("elsewhere", card(true, None, false, false), true, None),
        ("failed", card(false, Some(Said::Failed { message: "Made-up refusal: Orbiters could not be reached.".into() }), false, false), true, Some(Part::NotNow)),
        ("busy", card(false, None, true, false), true, None),
    ];
    for (lang, tag) in [
        (orbiters_i18n::Language::En, "en"),
        (orbiters_i18n::Language::De, "de"),
        (orbiters_i18n::Language::Es, "es"),
        (orbiters_i18n::Language::Fr, "fr"),
        (orbiters_i18n::Language::Ja, "ja"),
        (orbiters_i18n::Language::PtBr, "pt-BR"),
    ] {
        orbiters_i18n::set_language(lang);
        for (state, c, with_picture, hover) in &states {
            let size = c.size();
            let [w, h] = if c.tall() { ui::VR_TALL_PX } else { ui::VR_PX };
            let mut canvas = Canvas::new(w, h);
            let tex = canvas.ctx().load_texture("link-face", avatar_portrait(4), TextureOptions::LINEAR);
            for _ in 0..2 {
                canvas.paint(0.0, |p| ui::paint(p, egui::Pos2::ZERO, ui::VR_S, crate::world_notice::GROUND, c, with_picture.then(|| tex.id()), *hover));
            }
            let path = out.join(format!("vrchat-link-vr-{state}-{tag}.png"));
            save_png(&path, &over_ground(canvas.pixels(), w, h))?;
            println!("{}", path.display());

            let (dw, dh) = ((size.x + 60.0) as u32, (size.y + 40.0) as u32);
            let mut desk = Canvas::new(dw, dh);
            let dtex = desk.ctx().load_texture("link-desk-face", avatar_portrait(4), TextureOptions::LINEAR);
            for _ in 0..2 {
                desk.paint(0.0, |p| ui::paint(p, pos2(30.0, 20.0), 1.0, crate::world_notice::GROUND, c, with_picture.then(|| dtex.id()), *hover));
            }
            let path = out.join(format!("vrchat-link-desk-{state}-{tag}.png"));
            save_png(&path, &over_ground(desk.pixels(), dw, dh))?;
            println!("{}", path.display());
        }
    }
    orbiters_i18n::set_language(orbiters_i18n::Language::En);
    Ok(())
}
