//! The cards in their real windows, over windows of ours, for whoever looks at them: `ORBITERS_CARDS_LOOK` names a folder for the pictures.
//! It shows on the desktop it runs on (`night-1119/hidden-desktop.py` has one nobody sees), so it is no test of the suite.

use super::host::{place, show, Door, Picture, Window};
use crate::controller::notify_sounds::Cue;
use crate::desktop_notify::{self, preview_notice, DesktopNotice};
use crate::state::Snapshot;
use orbiters_n4n0_core::watches::When;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, CAPTUREBLT, SRCCOPY};
use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, UpdateLayeredWindow, SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOW_EX_STYLE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT};

const SIDE: i32 = 620;

/// What the ground is at a pixel, `t` seconds on.
type Ground = fn(i32, i32, f32) -> [u8; 3];

fn white(x: i32, y: i32, _: f32) -> [u8; 3] {
    // A page of text.
    if y % 26 < 9 && (x * 7 + y / 26 * 131) % 97 > 11 && x % 610 > 40 { [70, 74, 82] } else { [255; 3] }
}

fn dark(x: i32, y: i32, _: f32) -> [u8; 3] {
    if y % 26 < 9 && (x * 7 + y / 26 * 131) % 97 > 11 && x % 610 > 40 { [150, 156, 168] } else { [14, 16, 21] }
}

fn busy(x: i32, y: i32, t: f32) -> [u8; 3] {
    let (x, y) = (x as f32 + t * 140.0, y as f32);
    let wave = |a: f32| (127.5 + 127.5 * a.sin()) as u8;
    let square = ((x / 46.0) as i32 + (y / 46.0) as i32) % 3;
    match square {
        0 => [wave(x / 60.0), 40, wave(y / 50.0)],
        1 => [250, wave(x / 90.0), 60],
        _ => [20, wave((x + y) / 70.0), 230],
    }
}

/// The ground `of`, laid in the corner the cards come to, under them.
struct Under {
    window: Window,
    picture: Picture,
    of: Ground,
}

impl Under {
    fn new(of: Ground) -> Self {
        let style = WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0);
        let mut out = Self { window: Window::new(style, [SIDE; 2], None).unwrap(), picture: Picture::new([SIDE; 2]).unwrap(), of };
        out.at(0.0);
        // SAFETY: a window of ours.
        let _ = unsafe { ShowWindow(out.window.0, SW_SHOWNOACTIVATE) };
        out
    }

    fn at(&mut self, t: f32) {
        let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
        for y in 0..SIDE {
            for x in 0..SIDE {
                let [r, g, b] = (self.of)(x, y, t);
                rgba.extend([r, g, b, 255]);
            }
        }
        self.picture.take(&rgba, [0, 0, SIDE as u32, SIDE as u32]);
        let p = place();
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        // SAFETY: a window and a picture of ours.
        unsafe { UpdateLayeredWindow(self.window.0, None, Some(&POINT { x: p.right - SIDE, y: p.bottom - SIDE }), Some(&SIZE { cx: SIDE, cy: SIDE }), Some(self.picture.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA) }.unwrap();
    }
}

/// The corner of the screen as it is, written to `file`.
fn shoot(file: &std::path::Path) {
    let p = place();
    let picture = Picture::new([SIDE; 2]).unwrap();
    // SAFETY: a copy into a picture of ours, whose bytes are read once it is there.
    let bgra = unsafe {
        let screen = GetDC(None);
        BitBlt(picture.dc, 0, 0, SIDE, SIDE, Some(screen), p.right - SIDE, p.bottom - SIDE, SRCCOPY | CAPTUREBLT).unwrap();
        ReleaseDC(None, screen);
        std::slice::from_raw_parts(picture.bits, (SIDE * SIDE * 4) as usize)
    };
    let rgba: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    image::save_buffer(file, &rgba, SIDE as u32, SIDE as u32, image::ColorType::Rgba8).unwrap();
}

fn news() -> Vec<DesktopNotice> {
    let id = |n: u32| format!("usr_00000000-0000-4000-8000-{n:012}");
    vec![preview_notice(Cue::Message), DesktopNotice::alert(&id(2), "Pixel Fox", When::AskMe, None), DesktopNotice::alert(&id(1), "Nova Sample", When::Online, None)]
}

#[test]
#[ignore = "a look, not a check"]
fn a_look_at_them() {
    let folder = std::path::PathBuf::from(std::env::var_os("ORBITERS_CARDS_LOOK").expect("a folder"));
    let mut s = Snapshot::default();
    s.launcher = orbiters_core::launcher::sample().into();
    if let Ok(settings) = std::fs::read_to_string(folder.join("appearance.json")) {
        s.settings.appearance = serde_json::from_str(&settings).unwrap();
    }
    s.settings.reduce_motion = std::env::var_os("ORBITERS_CARDS_STILL").is_some();
    let s = Arc::new(s);
    // (Whoever started this reads its memory at each of these lines.)
    let say = |what: String| {
        println!("{what}");
        std::thread::sleep(Duration::from_millis(300));
    };
    say("before the first card".into());
    for (name, of) in [("white", white as Ground), ("dark", dark), ("busy", busy)] {
        let mut under = Under::new(of);
        let state = s.clone();
        let up = std::thread::spawn(move || {
            let door = Door { open: Arc::new(|p| println!("opens {p}")), press: Arc::new(|d, _| println!("presses {d:?}")), look: Arc::new(move || Some(state.clone())), pictures: Arc::new(|| None) };
            news().into_iter().for_each(desktop_notify::tell);
            show(&door);
        });
        let began = Instant::now();
        // As they come, as they stand, and with the ground moved on behind them.
        for (step, at) in [(0, 0.10f32), (1, 0.22), (2, 0.34), (3, 0.6), (4, 2.0), (5, 2.5), (6, 3.0)] {
            while began.elapsed().as_secs_f32() < at {
                std::thread::sleep(Duration::from_millis(4));
            }
            if step >= 5 {
                under.at(at);
                std::thread::sleep(Duration::from_millis(80));
            }
            shoot(&folder.join(format!("{name}-{step}.png")));
        }
        say(format!("{name}: cards up"));
        up.join().unwrap();
        say(format!("{name}: gone"));
    }
    std::thread::sleep(Duration::from_secs(3));
    say("at rest".into());
}
