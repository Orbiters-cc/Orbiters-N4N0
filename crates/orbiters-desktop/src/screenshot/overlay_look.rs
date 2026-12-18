//! `--only overlay-look` (batch 1213): the overlay's Settings page in two columns, and its two looks (Optimized, Best look) on
//! All tools, a page under its head with the tabs, and Settings, at the sheet sizes there are. Made-up facts; the sheets are painted as
//! the app paints them.

use super::orbit::{qm_scene, recent};
use crate::overlay::orbit::panels::{self, Facts, Sheet};
use egui::vec2;
use orbiters_core::settings::{MenuLook, MenuRendering, OrbitSettings};
use crate::overlay::orbit::ground;
use orbiters_core::appearance::{AppearanceSettings, Background};
use std::path::Path;

pub(super) fn shots(out: &Path) -> anyhow::Result<()> {
    let hd = vec2(1280.0, 720.0);
    let idle = Facts { recent: recent(), timer: 3, n4n0: true, desktop: true, music: Some(("The Weeknd - Moth to a Flame".into(), true)), ..Default::default() };
    let sheet = |orbit: OrbitSettings, which: Sheet, title: &str| Facts {
        orbit,
        sheet: Some(which),
        sheet_title: orbiters_i18n::tr(title).into(),
        beside_wing: true,
        vr_output: Some("Speakers (Realtek Audio)".into()),
        ..idle.clone()
    };
    let plain = OrbitSettings::default();
    panels::set_style(&plain);
    for (size, client) in [("720", hd), ("1080", vec2(1920.0, 1080.0)), ("narrow", vec2(800.0, 800.0))] {
        qm_scene(&format!("look-settings-desk-{size}"), out, client, &sheet(plain, Sheet::Settings, "Settings"), None, Some(Sheet::Settings))?;
    }
    qm_scene("look-settings-vr", out, hd, &Facts { desktop: false, ..sheet(plain, Sheet::Settings, "Settings") }, None, Some(Sheet::Settings))?;
    let retro = OrbitSettings { theme: MenuLook::Retro, ..plain };
    panels::set_style(&retro);
    qm_scene("look-settings-retro", out, hd, &Facts { desktop: false, ..sheet(retro, Sheet::Settings, "Settings") }, None, Some(Sheet::Settings))?;
    panels::set_style(&plain);
    qm_scene("look-all-tools", out, hd, &sheet(plain, Sheet::All, "All tools"), None, Some(Sheet::All))?;
    qm_scene("look-pictures", out, hd, &sheet(plain, Sheet::Pictures, "Pictures"), None, Some(Sheet::Pictures))?;
    // Optimized: solid tinted ground, fast rounded corners, zero background texture or frost.
    let opt = OrbitSettings { rendering: MenuRendering::Optimized, ..plain };
    panels::set_style(&opt);
    qm_scene("look-opt-all-tools", out, hd, &sheet(opt, Sheet::All, "All tools"), None, Some(Sheet::All))?;
    qm_scene("look-opt-pictures", out, hd, &sheet(opt, Sheet::Pictures, "Pictures"), None, Some(Sheet::Pictures))?;
    qm_scene("look-opt-settings", out, hd, &sheet(opt, Sheet::Settings, "Settings"), None, Some(Sheet::Settings))?;
    qm_scene("look-opt-all-tools-vr", out, hd, &Facts { desktop: false, ..sheet(opt, Sheet::All, "All tools") }, None, Some(Sheet::All))?;
    // Best look: the frosted glass under All tools and under every page's head, and Settings with it chosen.
    let best = OrbitSettings { rendering: MenuRendering::BestLook, ..plain };
    panels::set_style(&best);
    qm_scene("look-best-all-tools", out, hd, &sheet(best, Sheet::All, "All tools"), None, Some(Sheet::All))?;
    qm_scene("look-best-pictures", out, hd, &sheet(best, Sheet::Pictures, "Pictures"), None, Some(Sheet::Pictures))?;
    qm_scene("look-best-settings", out, hd, &sheet(best, Sheet::Settings, "Settings"), None, Some(Sheet::Settings))?;
    qm_scene("look-best-all-tools-vr", out, hd, &Facts { desktop: false, ..sheet(best, Sheet::All, "All tools") }, None, Some(Sheet::All))?;
    // The opening, frame by frame, by the window's own code at the sheets' size: every frame's background, and All tools over some of them.
    qm_scene("look-best-all-tools", out, hd, &sheet(best, Sheet::All, "All tools"), None, Some(Sheet::All))?;
    if let Some((look, px)) = ground::now_for_screenshot() {
        let dir = out.join("opening");
        std::fs::create_dir_all(&dir)?;
        let ppp = px[0] as f32 / 704.0;
        let mut opening = crate::appearance::Opening::new(&look, orbiters_ui::glow::Mood::Idle, px, ppp)?;
        let mut log = String::new();
        for n in 0..400 {
            let t = n as f64 * crate::appearance::OPENING_FRAME;
            let began = std::time::Instant::now();
            let (still, done) = opening.next(t)?;
            let took = began.elapsed().as_secs_f64() * 1000.0;
            let mean = still.rgba.chunks(4).map(|c| c[0] as u64 + c[1] as u64 + c[2] as u64).sum::<u64>() / (still.rgba.len() as u64 / 4).max(1);
            log += &format!("{n} t={t:.3} took={took:.1}ms mean={mean} done={done}\n");
            if n % 3 == 0 || done {
                let image = egui::ColorImage::from_rgba_premultiplied([still.px[0] as usize, still.px[1] as usize], &still.rgba);
                orbiters_ui::offscreen::save_png(&dir.join(format!("frame-{n:03}.png")), &image)?;
            }
            if [0, 9, 30, 60].contains(&n) || done {
                ground::show_for_screenshot(&still);
                qm_scene(&format!("look-best-opening-{n:03}"), out, hd, &sheet(best, Sheet::All, "All tools"), None, Some(Sheet::All))?;
            }
            if done {
                break;
            }
        }
        std::fs::write(dir.join("frames.txt"), log)?;
        // Over brighter backgrounds the glass shows more of what it frosts: each look on two of them, then the default again.
        for (name, background) in [("grainient", Background::Grainient), ("shards", Background::AeroShards2)] {
            ground::follow(&AppearanceSettings { background, ..look.clone() });
            for (rendering, o) in [("optimized", plain), ("best", best)] {
                panels::set_style(&o);
                qm_scene(&format!("look-{name}-{rendering}-all-tools"), out, hd, &sheet(o, Sheet::All, "All tools"), None, Some(Sheet::All))?;
                qm_scene(&format!("look-{name}-{rendering}-pictures"), out, hd, &sheet(o, Sheet::Pictures, "Pictures"), None, Some(Sheet::Pictures))?;
            }
        }
        ground::follow(&look);
        // The helper process that makes the pictures in the app (ground_helper) gives the very bytes this process makes, and an opening's frames too.
        let mood = orbiters_ui::glow::Mood::Idle;
        let began = std::time::Instant::now();
        let here = crate::appearance::still(&look, mood, px, ppp)?;
        let here_ms = began.elapsed().as_millis();
        let began = std::time::Instant::now();
        let there = crate::ground_helper::still(&look, mood, px, ppp)?;
        let there_ms = began.elapsed().as_millis();
        let differ = here.rgba.iter().zip(&there.rgba).filter(|(a, b)| a != b).count();
        let mut report = format!("still {px:?}: here {here_ms} ms, helper {there_ms} ms, {differ} bytes differ, same size {}, same ground {}\n", here.rgba.len() == there.rgba.len(), here.ground == there.ground);
        let mut helper = crate::ground_helper::Helper::start()?;
        helper.open(&look, mood, px, ppp)?;
        let mut local = crate::appearance::Opening::new(&look, mood, px, ppp)?;
        for n in [0u32, 1, 2, 30, 60] {
            let t = n as f64 * crate::appearance::OPENING_FRAME;
            let began = std::time::Instant::now();
            let (a, _) = helper.next(t)?;
            let took = began.elapsed().as_millis();
            let (b, _) = local.next(t)?;
            report += &format!("opening frame {n}: helper {took} ms, {} bytes differ\n", a.rgba.iter().zip(&b.rgba).filter(|(x, y)| x != y).count());
        }
        drop(helper);
        std::fs::write(out.join("helper.txt"), report)?;
    }
    panels::set_style(&plain);
    Ok(())
}
