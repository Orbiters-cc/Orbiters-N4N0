//! --orbit-lab hand <folder>. Own windows, synthetic MP4s, no input,
//! no game or network. Exercise a quality change before showing any window.
use super::super::{
    capture::{Ask, Looker, Search},
    game::{Game, Shot},
    hand::Surface,
    panel::PanelWindow,
};
use crate::hand_player::{
    quad5,
    quality::Quality,
    resolve::{Answer, Offer},
    Session,
};
use anyhow::{ensure, Context, Result};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSDate, NSRunLoop};
use orbiters_core::{
    mac_windows::{self, MacWindow},
    video::CropRect,
};
use orbiters_video::encoder::{AvEncoder, EncoderConfig};
use std::path::Path;
use std::time::{Duration, Instant};

fn clip(dir: &Path, height: u32) -> Result<Offer> {
    let path = dir.join(format!("bars-{height}.mp4"));
    let width = height * 16 / 9;
    let mut enc = AvEncoder::open(EncoderConfig {
        path: path.clone(),
        out_width: width,
        out_height: height,
        fps: 24,
        bitrate_bps: 1_000_000,
        with_audio: false,
        fragmented: false,
    })?;
    let colours =
        [[229, 233, 238, 255], [246, 197, 58, 255], [40, 200, 215, 255], [51, 177, 106, 255], [186, 86, 194, 255], [218, 69, 69, 255], [42, 94, 189, 255]];
    let mut pixels = vec![0; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let at = ((y * width + x) * 4) as usize;
            let col = if y > height * 3 / 4 {
                let v = (x * 240 / width) as u8;
                [v, v, v, 255]
            } else {
                colours[(7 * x / width) as usize]
            };
            pixels[at..at + 4].copy_from_slice(&col);
        }
    }
    let stride = width as usize * 4;
    for i in 0..144 {
        let start = height as usize * 7 / 8 * stride;
        let row = &mut pixels[start..start + stride];
        row.fill(255);
        row[0..(i % 48 + 1) * stride / 48].fill(0);
        for alpha in row.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        for y in 1..height as usize / 20 {
            pixels.copy_within(start..start + stride, start + y * stride);
        }
        enc.write_rgba_frame(&pixels, width, height, stride, false, CropRect { x: 0, y: 0, width, height }, i as i64 * 10_000_000 / 24, 10_000_000 / 24)?;
    }
    enc.finalize()?;
    Ok(Offer { format_id: height.to_string(), url: path.to_string_lossy().into_owned(), width, height, fps: 24., mp4: true })
}

fn turn() {
    NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
}

// Ask macOS for just the lab windows, including when another application
// covers them. Combine the two window screenshots at the positions reported
// by the window server. Never capture pixels from another application.
fn capture(game: &Game, panel: Option<&PanelWindow>, path: &Path) -> Result<()> {
    let list = mac_windows::on_screen().context("window list")?; // i18n: not shown (lab diagnostic)
    let ours = |id| list.iter().position(|v| v.id == id && v.owner == std::process::id()).context("lab window offscreen"); // i18n: not shown (lab diagnostic)
    let game_at = ours(game.window.id)?;
    let shot = |i: usize| -> Result<image::RgbaImage> {
        let png = super::picture_of(list[i].id, i as u64).context("window screenshot")?; // i18n: not shown (lab diagnostic)
        Ok(image::load_from_memory(&png)?.into_rgba8())
    };
    let mut scene = shot(game_at)?;
    if let Some(panel) = panel {
        let panel_at = ours(panel.number() as u32)?;
        ensure!(panel_at < game_at, "movie is behind the stand-in"); // i18n: not shown (lab diagnostic)
        let (w, m) = (list[game_at], list[panel_at]);
        let movie = shot(panel_at)?;
        let scale = f64::from(scene.width()) / w.width;
        let x = ((m.x - w.x) * scale).round() as i64;
        let y = ((m.y - w.y) * scale).round() as i64;
        println!("Mac window screenshots {:?} and {:?} at ({x}, {y})", scene.dimensions(), movie.dimensions());
        movie.save(path.with_file_name("movie-window.png"))?;
        image::imageops::overlay(&mut scene, &movie, x, y);
    }
    scene.save(path)?;
    Ok(())
}

pub(super) fn run(dir: &Path) -> Result<()> {
    let mtm = MainThreadMarker::new().context("main thread")?; // i18n: not shown (lab diagnostic)
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    std::fs::create_dir_all(dir)?;
    let root = orbiters_core::paths::local_data_root();
    std::fs::create_dir_all(&root)?;
    let mut session = Session::lab(Answer {
        video_id: "hand-lab-01".into(),
        title: "".into(),
        live: false,
        duration_s: Some(6.),
        expires_unix: None,
        offers: vec![clip(&root, 180)?, clip(&root, 360)?],
    });
    let (width, height) = (960usize, 540usize);
    let mut field = quad5::Luma::new(width, height);
    field.pixels.fill(40);
    let place = quad5::Homography([680., 33., 119., -42., 382., 108., -0.045, 0.07, 1.]);
    quad5::draw_card(&mut field, &place, Some(72), None);
    let mut rgba: Vec<u8> = field.pixels.iter().flat_map(|&v| if v == 40 { [27, 37, 48, 255] } else { [v, v, v, 255] }).collect();
    let pid = std::process::id();
    let mut movie = Surface::default();
    let start = Instant::now();
    let mut switch = None;
    loop {
        session.poll();
        session.to_panel(Some(pid));
        let state = session.state();
        ensure!(start.elapsed() < Duration::from_secs(8), "{:?} {state:?}", session.phase());
        if let Some(at) = switch {
            if !session.switching() && state.native_height == 180 {
                ensure!(state.position_s >= at && state.frames > 0);
                println!("quality 360 to 180, {at:.3} to {:.3} s", state.position_s);
                break;
            }
        } else if state.frames > 1 && state.position_s > 0.15 {
            ensure!(state.native_height == 360);
            switch = Some(state.position_s);
            session.set_quality(Quality::Lines(180));
        }
        turn();
    }
    let mut stand = PanelWindow::new(mtm, [960, 540], 2.);
    let mut game = Game {
        window: MacWindow { id: stand.number() as u32, owner: pid, x: 64., y: 100., width: 480., height: 270., layer: 2, on_screen: true, alpha: Some(1.) },
        title: 0.,
        scale: 2.,
    };
    let looker = Looker::start();
    let began = Instant::now();
    stand.picture(&rgba, [0, 0, 960, 540]);
    stand.place(&game, [0, 0], 255, false);
    stand.over_game(&game);
    for _ in 0..5 {
        turn();
    }
    game.window = mac_windows::window(game.window.id).context("stand-in window")?; // i18n: not shown (lab diagnostic)
    let target = movie.follow(&game, pid, &session.video_id, session.window_session, Some(72));
    capture(&game, None, &dir.join("marks.png"))?;
    looker.ask(Some(Ask {
        window: game.window.id,
        owner: pid,
        shot: Shot::of(&game),
        menus: false,
        every: Duration::ZERO,
        camera: None,
        hand: Some(target),
        search: Search::InPlace,
        look: 1,
        began,
        keep: false,
    }));
    let mut shown = None;
    loop {
        turn();
        session.poll();
        session.to_panel(Some(pid));
        if let Some(t) = looker.trouble() {
            anyhow::bail!("{t:?}");
        }
        ensure!(began.elapsed() < Duration::from_secs(3), "panel missing, capture {:?}, state {:?}", looker.running(), session.state()); // i18n: not shown (lab diagnostic)
        for answer in looker.answers() {
            movie.observe(answer.at, answer.hand);
        }
        movie.show(mtm, Instant::now(), &game, None);
        if let Some(panel) = movie.visible() {
            ensure!(!panel.catches());
            let first = shown.get_or_insert_with(Instant::now);
            if first.elapsed() > Duration::from_millis(150) {
                println!("stand-in {:?}, movie {:?} {:?} after {:?}, {:?}", game.window, panel.spot(), panel.px(), began.elapsed(), session.state());
                capture(&game, Some(panel), &dir.join("hand-player.png"))?;
                movie.cover();
                ensure!(movie.visible().is_none());
                break;
            }
        }
        // Keep the mock window producing frames while ScreenCaptureKit starts.
        rgba[0] = rgba[0].wrapping_add(1);
        stand.picture(&rgba, [0, 0, 1, 1]);
        stand.place(&game, [0, 0], 255, false);
    }
    stand.hide();
    Ok(())
}
