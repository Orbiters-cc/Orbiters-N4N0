//! `--only b1291-menus`: our own Quick Menu as it opens while the avatar is worn before VRChat has an instance: Home, the launcher, on its page
//! with the side tiles round it, seen straight on, on either hand; All tools pointed at; in English and German. Then the trackers' marks at
//! the steps of a calibration (no words on them).

use super::orbit::b1264_menus as menus;
use super::{dashboard, Scenario};
use crate::overlay::orbit::before::Worn;
use anyhow::Context as _;
use std::path::Path;

pub(super) fn shots(out: &Path, scenarios: &[Scenario]) -> anyhow::Result<()> {
    let worn = Worn { avatar: true, mirror: false, trackers: true, calibrating: false };
    for language in [orbiters_i18n::Language::En, orbiters_i18n::Language::De] {
        orbiters_i18n::in_language(language, || -> anyhow::Result<()> {
            let tag = language.tag();
            // Signed out of VRChat, and with the friends and the instances of someone signed in.
            for (scene, name) in [("home", "signed-out"), ("launcher-pictures-cached", "signed-in"), ("b1220-home-idle-no-close-all", "play")] {
                let sc = scenarios.iter().find(|s| s.name == scene).with_context(|| format!("no scene {scene}"))?;
                for (hand, laser, how) in [(0, None, "left"), (1, Some("All tools"), "right-pointed")] {
                    let home = dashboard::launcher_page(sc, menus::page_px(), laser)?;
                    menus::on_home(out, &format!("b1291-first-page-{name}-{how}-{tag}"), worn, hand, &home)?;
                }
            }
            Ok(())
        })?;
    }
    menus::measured(out, "all")?;
    Ok(())
}
