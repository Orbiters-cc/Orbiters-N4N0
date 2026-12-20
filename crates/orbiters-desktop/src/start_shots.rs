//! `ORBITERS_START_SHOTS=<folder>` (the start bench's captures, batch 1230): what the window drew at its start, saved as
//! PNG: its first frame, the frame 100 ms after it, and the page 4 s after (settled). Each file is named with the time of
//! the frame it holds from the window's first frame (`1-first-0ms.png`, `2-after-103ms.png`, `3-settled-4012ms.png`). A
//! developer's switch: nothing happens without it.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct Shots {
    folder: PathBuf,
    first: Instant,
    asked: usize,
}

static SHOTS: Mutex<Option<Shots>> = Mutex::new(None);

const WHEN: [(&str, Duration); 3] = [("first", Duration::ZERO), ("after", Duration::from_millis(100)), ("settled", Duration::from_secs(4))];

/// Once a frame of the window, before it is drawn.
pub fn follow(ctx: &egui::Context) {
    let Some(folder) = std::env::var_os("ORBITERS_START_SHOTS").map(PathBuf::from) else { return };
    let mut shots = SHOTS.lock().unwrap_or_else(|p| p.into_inner());
    let shots = shots.get_or_insert_with(|| Shots { folder, first: Instant::now(), asked: 0 });
    let Some((label, at)) = WHEN.get(shots.asked).copied() else { return };
    let since = shots.first.elapsed();
    if since < at {
        ctx.request_repaint_after(at - since);
        return;
    }
    shots.asked += 1;
    let (n, folder) = (shots.asked, shots.folder.clone());
    let ms = since.as_millis();
    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
        let _ = std::fs::create_dir_all(&folder);
        let path = folder.join(format!("{n}-{label}-{ms}ms.png"));
        if let Some(img) = image::RgbaImage::from_raw(image.size[0] as u32, image.size[1] as u32, image.as_raw().to_vec()) {
            let _ = img.save(&path);
        }
    })));
    ctx.request_repaint();
}
