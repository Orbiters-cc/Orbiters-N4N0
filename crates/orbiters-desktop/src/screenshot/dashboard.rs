//! `--only dashboard`: the Orbiters tab of SteamVR's dashboard (`overlay::tab`, the window's Home) as SteamVR gets it,
//! painted on the CPU at its real size ([`tab::PX`]), beside the window's Home drawn from the same scenario by the window
//! (`dashboard-<name>.png`, `dashboard-<name>-window.png`, and both side by side in `dashboard-<name>-compare.png`). Home's
//! own scenarios (`home`, its feature pages), All tools, a laser on a card, a field typing with SteamVR's keyboard, and the
//! person's background behind it.

use super::{render, stage_home, vrchat_kept, Frames, Scenario};
use crate::backend::{Ctl, Local};
use crate::controller::Controller;
use crate::overlay::tab::{self, Tab};
use egui::{Event, Pos2, RawInput, Rect, Vec2, ViewportId, ViewportInfo};
use orbiters_n4n0_core::menu::Page as MenuPage;
use orbiters_ui::offscreen::{save_png, Offscreen};
use std::path::Path;
use std::time::{Duration, Instant};

/// The window Home is compared with: Home's part of it is as wide as the tab (the sidebar beside it), at the tab's pixels a
/// point.
const WINDOW: Vec2 = Vec2::new(tab::SIZE.x + 232.0, tab::SIZE.y + 40.0);

/// What is done to the tab on top of its scenario.
#[derive(Clone, Copy, PartialEq)]
enum Extra {
    None,
    /// All tools open.
    AllTools,
    /// The laser on the control of this label (its hover, under SteamVR's laser).
    Laser(&'static str),
    /// The laser pressed on the page's first text field: it has the keyboard (SteamVR's opens).
    Typing,
    /// Settings' Aero Shards 2 behind it.
    Background,
}

pub(super) fn shots(gpu: &mut Offscreen, out: &Path, scenarios: &[Scenario], scale: f32) -> anyhow::Result<()> {
    let _ = scale;
    orbiters_ui::widgets::watch_controls();
    let home = scenarios.iter().find(|s| s.name == "home").expect("the home scenario");
    // Home's feature pages, each as its first scenario has it.
    let mut shots: Vec<(String, &Scenario, Extra)> = vec![
        ("home".into(), home, Extra::None),
        ("home-laser".into(), home, Extra::Laser("All tools")),
        ("all-tools".into(), home, Extra::AllTools),
        ("home-aero-shards-2".into(), home, Extra::Background),
    ];
    for page in [MenuPage::Call, MenuPage::Tracking, MenuPage::Suggest, MenuPage::Search, MenuPage::Instances, MenuPage::States, MenuPage::Music, MenuPage::Light] {
        if let Some(sc) = scenarios.iter().find(|s| s.home.is_some_and(|h| h.page == page)) {
            shots.push((sc.name.to_string(), sc, Extra::None));
        }
    }
    if let Some(sc) = scenarios.iter().find(|s| s.home.is_some_and(|h| h.page == MenuPage::Suggest)) {
        shots.push(("suggest-typing".into(), sc, Extra::Typing));
    }
    for (name, sc, extra) in shots {
        let mut snapshot = sc.snapshot.clone();
        if extra == Extra::Background {
            snapshot.settings.appearance.background = orbiters_core::appearance::Background::AeroShards2;
        }
        let name = if name.starts_with("home") { format!("dashboard-{}", name.trim_start_matches("home").trim_start_matches('-')).trim_end_matches('-').to_string() } else { format!("dashboard-{name}") };
        let name = if name == "dashboard" { "dashboard-home".to_string() } else { name };
        let base = Scenario {
            name: sc.name,
            page: sc.page,
            snapshot,
            frames: sc.frames,
            open_detail: false,
            toasts: Vec::new(),
            pointer: None,
            scroll: 0.0,
            world: None,
            home: sc.home,
            library: None,
        };
        let started = Instant::now();
        let (tab_px, keyboard) = paint(&base, extra)?;
        println!("{name}: painted in {} ms{}", started.elapsed().as_millis(), if keyboard { " (SteamVR's keyboard asked for)" } else { "" });
        let tab_image = egui::ColorImage::from_rgba_premultiplied([tab::PX[0] as usize, tab::PX[1] as usize], &tab_px);
        let path = out.join(format!("{name}.png"));
        save_png(&path, &tab_image)?;
        println!("{}", path.display());
        // The window's Home, from the same scenario (All tools and the laser are the tab's alone).
        let window_path = out.join(format!("{name}-window.png"));
        render(Some(gpu), &base, tab::PPP, WINDOW, &window_path, Frames::default())?;
        let window = image::open(&window_path)?.to_rgba8();
        let (ww, wh) = (window.width() as usize, window.height() as usize);
        let (tw, th) = (tab::PX[0] as usize, tab::PX[1] as usize);
        let gap = 40;
        let (cw, ch) = (tw + gap + ww, th.max(wh));
        let mut compare = vec![egui::Color32::from_gray(24); cw * ch];
        for y in 0..th {
            compare[y * cw..y * cw + tw].copy_from_slice(&tab_image.pixels[y * tw..(y + 1) * tw]);
        }
        for y in 0..wh {
            for x in 0..ww {
                let p = window.get_pixel(x as u32, y as u32).0;
                compare[y * cw + tw + gap + x] = egui::Color32::from_rgba_unmultiplied(p[0], p[1], p[2], 255);
            }
        }
        let path = out.join(format!("{name}-compare.png"));
        save_png(&path, &egui::ColorImage { size: [cw, ch], source_size: egui::vec2(cw as f32, ch as f32), pixels: compare })?;
        println!("{}", path.display());
    }
    Ok(())
}

/// The tab after its scenario's frames, as the overlay paints it: premultiplied RGBA, and whether SteamVR's keyboard was
/// asked for.
fn paint(sc: &Scenario, extra: Extra) -> anyhow::Result<(Vec<u8>, bool)> {
    paint_on(tab::PX, tab::PPP, sc, extra)
}

/// Home as our own Quick Menu's first page has it, on `px` pixels, `laser` on the control of that name.
pub(super) fn launcher_page(sc: &Scenario, px: [u32; 2], laser: Option<&'static str>) -> anyhow::Result<Vec<u8>> {
    orbiters_ui::widgets::watch_controls();
    Ok(paint_on(px, px[0] as f32 / 1024.0, sc, laser.map_or(Extra::None, Extra::Laser))?.0)
}

fn paint_on(px: [u32; 2], ppp: f32, sc: &Scenario, extra: Extra) -> anyhow::Result<(Vec<u8>, bool)> {
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl = Controller::new(sc.snapshot.settings.clone());
    vrchat_kept::member(&ctl, sc);
    ctl.set_snapshot(sc.snapshot.clone());
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl.clone()));
    let snap = backend.view();
    let mut tab = Tab::of(px, ppp);
    let mut sw = orbiters_ui::software::Software::new(px[0], px[1]);
    // The background's picture, made by the tab as in the headset (on its thread), waited for here.
    let waited = Instant::now();
    loop {
        if let Some(still) = tab.backdrop(&snap, Instant::now()) {
            anyhow::ensure!(sw.set_backdrop(Some(&still.rgba)), "the background's picture is {:?}, not the tab's size", still.px);
            break;
        }
        if !tab.backdrop_coming() || waited.elapsed() > Duration::from_secs(30) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if extra == Extra::AllTools {
        tab.home_mut().open_all_tools();
    }
    let mut image = Vec::new();
    let mut keyboard = false;
    let mut pointer: Option<Pos2> = None;
    let frames = sc.frames.max(90);
    for f in 0..frames {
        let t = f as f64 / 60.0;
        let mut events = Vec::new();
        // Where the laser is, once the control it is on was drawn.
        if let (Extra::Laser(label), None, true) = (extra, pointer, f >= 30) {
            pointer = orbiters_ui::widgets::control(&ctx, label).map(|(r, _)| r.center());
        }
        if let Some(at) = pointer {
            events.push(Event::PointerMoved(at));
        }
        // The laser's press on the field: it takes the keyboard.
        if extra == Extra::Typing && f == 40 {
            if let Some(field) = first_field(&ctx) {
                events.push(Event::PointerMoved(field));
                events.push(Event::PointerButton { pos: field, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
                events.push(Event::PointerButton { pos: field, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
            }
        }
        // SteamVR's keyboard typing into it.
        if extra == Extra::Typing && f == 60 {
            for typed in ["S", "a", "m", "p", "l", "e"] {
                tab.keyboard_mut().event(&orbiters_openvr::Event::keyboard_event(orbiters_openvr::event::KEYBOARD_CHAR_INPUT, typed), &mut events);
            }
        }
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(px[0] as f32, px[1] as f32) / ppp)), time: Some(t), events, ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(ppp), focused: Some(true), ..Default::default() });
        let mut full = ctx.run_ui(input, |ui| tab.show(ui, &snap, &backend));
        keyboard |= tab.keyboard_after(&ctx) == Some(tab::KeyboardCall::Show);
        // Home made its menu on the first frame.
        if let (Some(shot), 2) = (sc.home, f) {
            if let Some(host) = tab.home_mut().menu_host() {
                stage_home(host, shot);
            }
        }
        sw.set_textures(&mut full.textures_delta);
        let prims = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        image = sw.paint(&prims, full.pixels_per_point, orbiters_ui::theme::ink_950()).to_vec();
        sw.free_textures(&mut full.textures_delta);
    }
    Ok((image, keyboard))
}

/// A point in Suggest's field: above its Send button, which is under the field at the section's right.
fn first_field(ctx: &egui::Context) -> Option<Pos2> {
    orbiters_ui::widgets::control(ctx, "Send").map(|(send, _)| Pos2::new(send.center().x - 300.0, send.top() - 60.0))
}
