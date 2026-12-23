//! `--orbit-lab signs|film`: translation over a room that turns (tools/mac-overlay/game.c's `scene`), with no game.
//!
//! - `signs <out>` draws the room's wall: `wall.bgra` with signs in several languages on it, `blank.bgra` with the same boards and nothing written, `signs.txt` with where each is.
//! - `film <width> <height>`, then `to <file>` and `stop` on its standard input, films the whole screen, what a person sees, at the display's rate: raw frames, each with the time macOS showed it.
//!
//! `cargo run -p orbiters-translate --example translate_film` measures the film.

use super::super::capture::{dispatch_queue_create, trouble, CMSampleBufferGetImageBuffer, CMTime, CVPixelBufferLockBaseAddress, CVPixelBufferUnlockBaseAddress, SampleBuffer, READ_ONLY};
use anyhow::{ensure, Context as _, Result};
use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, NSObject};
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSArray, NSError};
use orbiters_core::locks::*;
use orbiters_translate::picture::{draw_text, Picture, Text};
use std::ffi::c_void;
use std::fmt::Write as _;
use std::io::{BufWriter, Write as _};
use std::path::Path;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

/// The wall in its picture's pixels, and how many are a metre (game.c and translate_film.rs have the same).
const WALL: [u32; 2] = [4080, 2040];
const METRE: f32 = 340.0;
/// A sign's board, in the wall's pixels.
const BOARD: [u32; 2] = [540, 250];

/// The signs: name, words, how tall the letters are, the board's colour and the letters', and its middle from the wall's, in metres (right, up).
struct Sign {
    name: &'static str,
    words: &'static [&'static str],
    size: f32,
    board: [u8; 3],
    ink: [u8; 3],
    at: [f32; 2],
}

// i18n: not shown (what the lab's room has written on its wall)
const SIGNS: [Sign; 8] = [
    Sign { name: "japanese", words: &["飲み物はカウンターで", "注文してください"], size: 46.0, board: [245, 240, 226], ink: [40, 36, 34], at: [-1.75, 0.55] },
    Sign { name: "korean", words: &["출구는 왼쪽에 있습니다"], size: 46.0, board: [28, 74, 122], ink: [250, 250, 250], at: [0.0, 0.55] }, // i18n: not shown (the lab)
    Sign { name: "french", words: &["Merci de ne pas", "toucher aux tableaux"], size: 46.0, board: [250, 250, 250], ink: [150, 24, 30], at: [1.75, 0.55] }, // i18n: not shown (the lab)
    Sign { name: "chinese", words: &["请在这里等候"], size: 52.0, board: [120, 26, 30], ink: [250, 226, 150], at: [-1.75, -0.55] },
    Sign { name: "german", words: &["Die Bar ist heute geschlossen"], size: 34.0, board: [36, 40, 44], ink: [240, 240, 236], at: [0.0, -0.55] }, // i18n: not shown (the lab)
    Sign { name: "small", words: &["El concierto empieza a las nueve", "Las entradas se venden en la puerta"], size: 25.0, board: [226, 236, 224], ink: [24, 50, 30], at: [1.75, -0.55] }, // i18n: not shown (the lab)
    Sign { name: "english", words: &["Welcome to the lounge"], size: 40.0, board: [240, 220, 150], ink: [30, 30, 30], at: [0.0, 1.5] }, // i18n: not shown (the lab)
    Sign { name: "far-right", words: &["La salle de jeux", "est au premier étage"], size: 42.0, board: [90, 60, 120], ink: [250, 250, 250], at: [3.6, 0.0] }, // i18n: not shown (the lab)
];

pub fn run(args: &[&str]) -> Result<bool> {
    match args {
        ["signs", out] => signs(Path::new(out))?,
        ["camera-signs", frames, w, h] => camera_signs(Path::new(frames), [w.parse()?, h.parse()?])?,
        ["film", w, h] => film([w.parse()?, h.parse()?])?,
        _ => return Ok(false),
    }
    Ok(true)
}

// --------------------------------------------------------------------------------------------- the room

fn hash(x: u32, y: u32) -> u32 {
    let mut h = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h ^ (h >> 13)
}

/// The wall itself: bricks, each of its own shade, with a little grain, and a few pictures without words.
fn bricks(x: u32, y: u32) -> [u8; 3] {
    let row = y / 51;
    let along = x + if row % 2 == 0 { 0 } else { 51 };
    let shade = if y % 51 < 4 || along % 102 < 4 { 40 } else { (hash(along / 102, row) % 46) as i32 - 18 };
    let grain = (hash(x / 3, y / 3) % 13) as i32 - 6;
    [118, 92, 80].map(|c| (c + shade + grain).clamp(0, 255) as u8)
}

/// Two of the signs in the picture of VRChat's camera panel (lab.rs's `camera.bgra`), and one beside the panel, which its Translate tile leaves alone. The panel is where VRChat draws
/// it in a window 720 high.
fn camera_signs(frames: &Path, [w, h]: [u32; 2]) -> Result<()> {
    let file = frames.join("camera.bgra");
    let mut picture = std::fs::read(&file)?;
    ensure!(picture.len() == (w * h * 4) as usize, "a picture of another size"); // i18n: not shown
    let k = h as f32 / 720.0;
    for (sign, [x, y, wide, high], size) in [(&SIGNS[0], [440.0, 240.0, 380.0, 110.0], 32.0), (&SIGNS[2], [440.0, 365.0, 380.0, 110.0], 32.0), (&SIGNS[1], [20.0, 560.0, 330.0, 70.0], 26.0)] {
        let [bw, bh] = [wide, high].map(|v: f32| (v * k) as u32);
        let texts: Vec<Text> = sign.words.iter().enumerate().map(|(i, t)| Text { text: (*t).into(), at: [16.0 * k, (12.0 + size * 1.35 * i as f32) * k], size: size * k, colour: sign.ink }).collect();
        let board = draw_text(bw, bh, sign.board, &texts);
        let (x0, y0) = ((w as f32 / 2.0 + (x - 640.0) * k) as u32, (y * k) as u32);
        for y in 0..bh {
            for x in 0..bw {
                let (to, from) = ((((y0 + y) * w + x0 + x) * 4) as usize, ((y * bw + x) * 4) as usize);
                picture[to..to + 3].copy_from_slice(&[board.rgba[from + 2], board.rgba[from + 1], board.rgba[from]]);
            }
        }
    }
    std::fs::write(&file, &picture)?;
    picture.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    Picture { width: w, height: h, rgba: picture }.save_png(&frames.join("camera-signs.png"))
}

fn signs(out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let [w, h] = WALL;
    let mut blank = vec![255u8; (w * h * 4) as usize];
    for (i, px) in blank.chunks_exact_mut(4).enumerate() {
        let [r, g, b] = bricks(i as u32 % w, i as u32 / w);
        px[..3].copy_from_slice(&[b, g, r]);
    }
    let mut wall = blank.clone();
    let mut list = String::new();
    for sign in &SIGNS {
        let [bw, bh] = BOARD;
        // (measured by drawing: the words' middle on the board's)
        let high = sign.size * 1.35;
        let top = (bh as f32 - high * sign.words.len() as f32) / 2.0;
        let mut texts: Vec<Text> = sign.words.iter().enumerate().map(|(i, t)| Text { text: (*t).into(), at: [30.0, top + high * i as f32], size: sign.size, colour: sign.ink }).collect();
        let ink = |p: &Picture| -> Option<[u32; 4]> {
            let mut r = [u32::MAX, u32::MAX, 0, 0];
            for (i, px) in p.rgba.chunks_exact(4).enumerate() {
                if px[..3].iter().zip(sign.board).any(|(a, b)| a.abs_diff(b) > 40) {
                    let (x, y) = (i as u32 % bw, i as u32 / bw);
                    r = [r[0].min(x), r[1].min(y), r[2].max(x + 1), r[3].max(y + 1)];
                }
            }
            (r[2] > r[0]).then_some(r)
        };
        let first = ink(&draw_text(bw, bh, sign.board, &texts)).context("a sign with nothing on it")?; // i18n: not shown
        ensure!(first[2] < bw - 4, "the words of {} do not fit their board", sign.name); // i18n: not shown
        let shift = (bw as f32 - (first[0] + first[2]) as f32) / 2.0;
        texts.iter_mut().for_each(|t| t.at[0] += shift);
        let board = draw_text(bw, bh, sign.board, &texts);
        let text = ink(&board).context("a sign with nothing on it")?; // i18n: not shown
        let (x0, y0) = ((w as f32 / 2.0 + sign.at[0] * METRE) as u32 - bw / 2, (h as f32 / 2.0 - sign.at[1] * METRE) as u32 - bh / 2);
        for y in 0..bh {
            for x in 0..bw {
                let (to, from) = ((((y0 + y) * w + x0 + x) * 4) as usize, ((y * bw + x) * 4) as usize);
                let rim = x < 6 || y < 6 || x >= bw - 6 || y >= bh - 6;
                let [r, g, b] = if rim { [70, 62, 54] } else { [board.rgba[from], board.rgba[from + 1], board.rgba[from + 2]] };
                wall[to..to + 3].copy_from_slice(&[b, g, r]);
                let [r, g, b] = if rim { [70, 62, 54] } else { sign.board };
                blank[to..to + 3].copy_from_slice(&[b, g, r]);
            }
        }
        writeln!(list, "{} {} {} {} {}", sign.name, x0 + text[0], y0 + text[1], text[2] - text[0], text[3] - text[1])?;
    }
    std::fs::write(out.join("wall.bgra"), &wall)?;
    std::fs::write(out.join("blank.bgra"), &blank)?;
    std::fs::write(out.join("signs.txt"), list)?;
    wall.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    Picture { width: w, height: h, rgba: wall }.save_png(&out.join("wall.png"))
}

// --------------------------------------------------------------------------------------------- the film

/// `kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange`.
const NV12: u32 = u32::from_be_bytes(*b"420v");

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVPixelBufferGetBaseAddressOfPlane(buffer: *mut c_void, plane: usize) -> *const u8;
    fn CVPixelBufferGetBytesPerRowOfPlane(buffer: *mut c_void, plane: usize) -> usize;
    fn CVPixelBufferGetWidth(buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(buffer: *mut c_void) -> usize;
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    fn CMSampleBufferGetPresentationTimeStamp(buffer: *mut SampleBuffer) -> CMTime;
}

/// How long macOS is given to list what is on the screen, and to begin.
const STARTS_WITHIN: Duration = Duration::from_secs(20);

struct Reel {
    size: [u32; 2],
    frames: Mutex<mpsc::SyncSender<(f64, Vec<u8>)>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "OrbitersLabFilm"]
    #[ivars = Reel]
    struct Camera;

    impl Camera {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _stream: *mut AnyObject, buffer: *mut SampleBuffer, kind: isize) {
            if kind != 0 {
                return;
            }
            let [w, h] = self.ivars().size.map(|v| v as usize);
            // SAFETY: plain queries of the buffer ScreenCaptureKit passes, its planes read within their own sizes while it is locked.
            unsafe {
                let image = CMSampleBufferGetImageBuffer(buffer);
                if image.is_null() || CVPixelBufferGetWidth(image) != w || CVPixelBufferGetHeight(image) != h || CVPixelBufferLockBaseAddress(image, READ_ONLY) != 0 {
                    return;
                }
                let at = CMSampleBufferGetPresentationTimeStamp(buffer);
                let mut out = Vec::with_capacity(w * h * 3 / 2);
                for (plane, rows) in [(0, h), (1, h / 2)] {
                    let (base, stride) = (CVPixelBufferGetBaseAddressOfPlane(image, plane), CVPixelBufferGetBytesPerRowOfPlane(image, plane));
                    for y in 0..rows {
                        out.extend_from_slice(std::slice::from_raw_parts(base.add(y * stride), w));
                    }
                }
                CVPixelBufferUnlockBaseAddress(image, READ_ONLY);
                if self.ivars().frames.locked().try_send((at.value as f64 / f64::from(at.timescale.max(1)), out)).is_err() {
                    println!("a frame was lost: the disk is slow"); // i18n: not shown
                }
            }
        }
    }
);

/// The whole screen as it is shown, into the file its standard input names (`to <path>`) until `stop`: `width height` (4 bytes each), then each frame's time and its two planes.
fn film(size: [u32; 2]) -> Result<()> {
    ensure!(size[0] % 2 == 0 && size[1] % 2 == 0, "an even size"); // i18n: not shown
    let _app = NSApplication::sharedApplication(MainThreadMarker::new().context("not on the main thread")?); // i18n: not shown
    let (tx, rx) = mpsc::channel();
    let done = RcBlock::new(move |content: *mut AnyObject, error: *mut NSError| {
        // SAFETY: what ScreenCaptureKit passes lives for the call; the display's filter is made within it and kept.
        let filter = unsafe {
            if content.is_null() {
                Err(format!("{:?}", trouble(error)))
            } else {
                let displays: Retained<NSArray<AnyObject>> = msg_send![content, displays];
                displays.iter().next().ok_or_else(|| "no display".to_string()).map(|display| { // i18n: not shown (the lab)
                    let none = NSArray::<AnyObject>::new();
                    let made: Allocated<AnyObject> = msg_send![class!(SCContentFilter), alloc];
                    let filter: Retained<AnyObject> = msg_send![made, initWithDisplay: &*display, excludingWindows: &*none];
                    Retained::into_raw(filter) as usize
                })
            }
        };
        let _ = tx.send(filter);
    });
    // SAFETY: ScreenCaptureKit's own method and block.
    unsafe {
        let () = msg_send![class!(SCShareableContent), getShareableContentExcludingDesktopWindows: false, onScreenWindowsOnly: true, completionHandler: &*done];
    }
    let filter = rx.recv_timeout(STARTS_WITHIN).context("macOS did not list what is on the screen")?.map_err(anyhow::Error::msg)?; // i18n: not shown (the lab)
    // SAFETY: retained once, above.
    let filter: Retained<AnyObject> = unsafe { Retained::from_raw(filter as *mut AnyObject) }.context("no filter")?; // i18n: not shown
    let (tx, frames) = mpsc::sync_channel(60);
    let camera = Camera::alloc().set_ivars(Reel { size, frames: Mutex::new(tx) });
    // SAFETY: NSObject's init on a freshly allocated object; then ScreenCaptureKit's own classes, methods and argument types.
    let (stream, _camera) = unsafe {
        let camera: Retained<Camera> = msg_send![super(camera), init];
        let config: Retained<AnyObject> = msg_send![class!(SCStreamConfiguration), new];
        let () = msg_send![&config, setWidth: size[0] as usize];
        let () = msg_send![&config, setHeight: size[1] as usize];
        let () = msg_send![&config, setPixelFormat: NV12];
        let () = msg_send![&config, setShowsCursor: true];
        let () = msg_send![&config, setQueueDepth: 8isize];
        let () = msg_send![&config, setMinimumFrameInterval: CMTime { value: 1, timescale: 120, flags: 1, epoch: 0 }];
        let made: Allocated<AnyObject> = msg_send![class!(SCStream), alloc];
        let none: *const AnyObject = std::ptr::null();
        let stream: Retained<AnyObject> = msg_send![made, initWithFilter: &*filter, configuration: &*config, delegate: none];
        let mut error: *mut NSError = std::ptr::null_mut();
        let queue = dispatch_queue_create(c"cc.orbiters.lab-film".as_ptr(), std::ptr::null());
        let added: bool = msg_send![&stream, addStreamOutput: &*camera, type: 0isize, sampleHandlerQueue: queue, error: &mut error];
        ensure!(added, "{:?}", trouble(error));
        (stream, camera)
    };
    let done = RcBlock::new(move |error: *mut NSError| {
        if !error.is_null() {
            // SAFETY: what ScreenCaptureKit passes lives for the call.
            println!("no film: {:?}", unsafe { trouble(error) }); // i18n: not shown
        }
    });
    // SAFETY: ScreenCaptureKit's own method and block.
    unsafe {
        let () = msg_send![&stream, startCaptureWithCompletionHandler: &*done];
    }
    frames.recv_timeout(STARTS_WITHIN).context("macOS did not start the film")?; // i18n: not shown
    println!("ready"); // i18n: not shown
    let (tx, asked) = mpsc::channel::<String>();
    std::thread::spawn(move || crate::worker::log_lines(std::io::stdin()).try_for_each(|line| tx.send(line)));
    let mut file: Option<(BufWriter<std::fs::File>, u32)> = None;
    loop {
        let ask = match asked.try_recv() {
            Ok(ask) => Some(ask),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
        };
        if let Some(ask) = ask {
            if let Some((mut file, n)) = file.take() {
                file.flush()?;
                println!("filmed {n}"); // i18n: not shown
            }
            if let Some(path) = ask.strip_prefix("to ") {
                let mut new = BufWriter::with_capacity(1 << 24, std::fs::File::create(path)?);
                size.iter().try_for_each(|v| new.write_all(&v.to_le_bytes()))?;
                file = Some((new, 0));
                println!("filming"); // i18n: not shown
            }
        }
        if let (Ok((at, frame)), Some((file, n))) = (frames.recv_timeout(Duration::from_millis(20)), &mut file) {
            file.write_all(&at.to_le_bytes())?;
            file.write_all(&frame)?;
            *n += 1;
        }
    }
}
