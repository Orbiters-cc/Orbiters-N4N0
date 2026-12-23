//! Coverage of a whole board (batch 1209): a world's staff-credits board in Japanese (the strings, sizes and colours of the
//! one Enzo showed, 2026-12-09), seen flat as VRChat's window shows it and at an angle, is read the desktop's way (the
//! reader, the tracker, the translator on its thread, the painter, every few looks), and each translation is drawn where
//! the desktop's window for it would be. Each line of the board is then scored by its letters' own pixels: fully
//! covered by one translation of the whole line, half covered, or untouched.
//! `cargo run --release --example translate_board -- <out folder> [--looks 12] [--scale 1.0] [--only flat|angled] [--vr]`.
//! `--vr` (batch 1209, leftovers): the headset's way instead. The board is in the room (straight ahead, `vr-front`, or turned,
//! `vr-angled`), seen by two eyes 64 mm apart, read as the overlay reads the world (`read_known_rows`, the lines shown kept
//! as settled rows), and each translation's quad is drawn where SteamVR puts it: its picture on its plane in the room, seen
//! from the left eye.
//! `--log` (2026-12-23): instead of that board, one like the log of updates of "JP Tutorial", the world the Mac's translation first ran in: lines close to each other in a
//! purple frame, seen well from the side, with a poster beside it; translated by the translator built in. Its translations stay on the sign, off each other's words.
//! Reads the models where `ORBITERS_TRANSLATE_MODELS` says (read only); needs `ORBITERS_ONNXRUNTIME`. Prints one table a
//! scenario and saves `<scenario>-before.png` and `<scenario>-after.png`.

use orbiters_translate::core::{Core, Quad, Reader};
use orbiters_translate::geometry::{self, EyeView, V3};
use orbiters_translate::picture::{draw_text, render_eye, Picture, Sign, Text};
use orbiters_translate::pipeline::{Engine, Look};
use orbiters_translate::place::Pair;
use orbiters_translate::provider::{Batch, Failure, Translator};
use orbiters_translate::view_track::{Lens, Pose, FOV_DEFAULT_DEG};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const BOARD: [u8; 3] = [72, 60, 49];
const INK: [u8; 3] = [242, 236, 226];

/// The board's lines: text, where (its top-left, pixels of a 1660 x 940 board), letter size, and an English translation.
const LINES: &[(&str, [f32; 2], f32, &str)] = &[
    ("スタッフクレジット", [215.0, 116.0], 40.0, "Staff Credits"),
    ("プロデューサー / ディレクター", [200.0, 202.0], 27.0, "Producer / Director"),
    ("3Dモデラー / デザイナー", [655.0, 202.0], 27.0, "3D Modeler / Designer"),
    ("運営", [1112.0, 202.0], 27.0, "Management"),
    ("ワールド設計・制作進行", [318.0, 301.0], 16.0, "World design and production"),
    ("エンジン・カズミ", [336.0, 330.0], 22.0, "Engine Kazumi"),
    ("X @Engine_Kazumi", [334.0, 360.0], 18.0, ""),
    ("プログラマー", [213.0, 424.0], 28.0, "Programmer"),
    ("メインシステム", [328.0, 517.0], 15.0, "Main system"),
    ("ureishi", [343.0, 540.0], 28.0, ""),
    ("X @aivrc", [342.0, 575.0], 18.0, ""),
    ("UI実装、ワールド最適化", [330.0, 640.0], 17.0, "UI implementation, world optimization"),
    ("ちう", [350.0, 662.0], 28.0, "Chiu"),
    ("X @ChiuGameProject", [347.0, 697.0], 18.0, ""),
    ("メインモデル", [780.0, 300.0], 14.0, "Main model"),
    ("kabe", [787.0, 322.0], 30.0, ""),
    ("X @wallL3D", [787.0, 360.0], 18.0, ""),
    ("バー部屋モデル", [780.0, 428.0], 14.0, "Bar room model"),
    ("さくらい〜", [790.0, 454.0], 24.0, "Sakurai~"),
    ("X @KiChan_VRC", [787.0, 487.0], 18.0, ""),
    ("カフェ部屋・チル部屋モデル", [779.0, 556.0], 14.0, "Cafe room and chill room models"),
    ("テンゴ ｜ ・モーリ", [790.0, 580.0], 22.0, "Tengo | Mori"),
    ("X @lafille_3dcg", [787.0, 610.0], 18.0, ""),
    ("UI/UXデザイン", [779.0, 677.0], 14.0, "UI/UX design"),
    ("ちはる", [790.0, 700.0], 26.0, "Chiharu"),
    ("X @Tiharelf", [787.0, 732.0], 18.0, ""),
    ("企画・運営", [1205.0, 302.0], 12.0, "Planning and management"),
    ("ナギサコネクト", [1240.0, 321.0], 32.0, "Nagisa Connect"),
    ("ご要望・ご感想をお待ちしてます！", [1140.0, 531.0], 17.0, "We look forward to your requests and feedback!"),
    ("X #ひまり旅館", [1207.0, 565.0], 18.0, "X #Himari Inn"),
    ("公式グループは下のボタンから", [1155.0, 614.0], 17.0, "Join the official group with the button below"),
    ("参加する", [1233.0, 660.0], 18.0, "Join"),
    ("スタッフクレジット", [595.0, 804.0], 18.0, "Staff Credits"),
    ("使用したアセット", [890.0, 800.0], 22.0, "Assets used"),
];

/// Answers from the table above; anything else (a piece of a line) as "piece" and its length, so that it shows.
struct Table(Arc<Mutex<Vec<String>>>);

impl Translator for Table {
    fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
        // As a translator would take them: "／" read "ノ", "・" read "·", "！" read "!", a "｜" missed.
        let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace() && !"/ノ|｜·・!！".contains(*c)).collect::<String>();
        Ok(batch
            .lines
            .iter()
            .map(|l| {
                self.0.lock().unwrap().push(l.text.clone());
                // Both ways: a short label read in the world is translated back to its own language before it shows (`roundtrip`).
                LINES.iter().find(|(t, ..)| squash(t) == squash(&l.text)).map(|(_, _, _, en)| en.to_string())
                    .or_else(|| LINES.iter().find(|(.., en)| en.eq_ignore_ascii_case(l.text.trim())).map(|(t, ..)| t.to_string()))
                    .unwrap_or_else(|| format!("piece {}", l.text.chars().count()))
            })
            .collect())
    }
}

fn board(only: Option<usize>, mask: bool) -> Picture {
    let texts: Vec<Text> = LINES
        .iter()
        .enumerate()
        .filter(|(i, _)| only.is_none_or(|o| o == *i))
        .map(|(_, (t, at, size, _))| Text { text: t.to_string(), at: *at, size: *size, colour: if mask { [255; 3] } else { INK } })
        .collect();
    draw_text(1660, 940, if mask { [0; 3] } else { BOARD }, &texts)
}

/// The log's lines (`--log`): text, where, letter size, colour.
const LOG: &[(&str, [f32; 2], f32, [u8; 3])] = &[
    ("ーーー更新ログーーー", [70.0, 40.0], 40.0, [70, 210, 220]),
    ("〇●2026/11/25●〇", [70.0, 100.0], 40.0, [120, 250, 60]),
    ("〇HUDの更新に伴い、以下の二点を更新しました。", [70.0, 160.0], 40.0, [250; 3]),
    ("・ワールド：新規インスタンスの形状を変更可能に", [80.0, 215.0], 40.0, [250; 3]),
    ("お気に入り登録", [240.0, 270.0], 40.0, [250; 3]),
    ("・上記に伴う全体の画像の差し替え", [80.0, 335.0], 40.0, [250; 3]),
    ("必要な箇所のみの修正", [240.0, 390.0], 32.0, [250; 3]),
    ("※まだワールド製作者のX(@tamsco274)が凍結し", [70.0, 480.0], 40.0, [250; 3]),
    ("ているため、連絡はDiscord（tamsco274）に", [70.0, 540.0], 40.0, [250; 3]),
    ("お願いします。", [70.0, 595.0], 32.0, [250; 3]),
];

fn log_board() -> Picture {
    let texts: Vec<Text> = LOG.iter().map(|(t, at, size, colour)| Text { text: t.to_string(), at: *at, size: *size, colour: *colour }).collect();
    let mut p = draw_text(1000, 940, [4, 4, 6], &texts);
    for y in 0..940u32 {
        for x in 0..1000u32 {
            if x < 10 || y < 10 || x >= 990 || y >= 930 {
                p.rgba[((y * 1000 + x) * 4) as usize..][..3].copy_from_slice(&[150, 30, 240]);
            }
        }
    }
    p
}

struct Scenario {
    name: &'static str,
    size: [u32; 2],
    /// The board in the room before the view (None: the board is the picture itself).
    sign: Option<Sign>,
}

fn shot(s: &Scenario, view: &EyeView, texture: Picture, room: [u8; 3]) -> Picture {
    // A grain on the room's walls, so that the other eye can verify depth anywhere, as in a world.
    if s.name.starts_with("vr") && room != [0; 3] {
        let sign = s.sign.clone().unwrap();
        return render_eye(view, s.size, &|d: V3| {
            let g = ((d[0] * 91.0).sin() * 9.0 + (d[1] * 67.0).cos() * 7.0) as i32;
            room.map(|c| (c as i32 + g).clamp(0, 255) as u8)
        }, &[Sign { picture: texture, ..sign }]);
    }
    match &s.sign {
        None => texture.resized(s.size[0], s.size[1]),
        Some(sign) => render_eye(view, s.size, &|_| room, &[Sign { picture: texture, ..sign.clone() }]),
    }
}

/// Where the desktop's window of a quad lies: centred on its direction, as wide and tall as it is seen from the eye.
fn window(q: &Quad, view: &EyeView) -> Option<[f32; 4]> {
    let c = geometry::origin(&q.pose);
    let d = geometry::norm(c);
    let f = view.pixels_per_radian();
    let (centre, [w, h]) = if std::env::var_os("BOARD_OLD_WINDOWS").is_some() { (view.project(c)?, [q.width / d * f, q.height / d * f]) } else { q.seen_from(view)? };
    Some([centre[0] - w / 2.0, centre[1] - h / 2.0, w, h])
}

/// Draws a quad's picture as the desktop does: an upright window, or along its outline when the line is seen slanted
/// (`BOARD_UPRIGHT`: always upright, as before batch 1209). Says the pixels it covers.
static VR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn draw_quad(over: &mut Picture, q: &Quad, view: &EyeView, alpha: &mut [f32]) -> Option<([f32; 4], std::collections::HashSet<usize>)> {
    let p = &q.picture;
    let rect = window(q, view)?;
    let warped = match (std::env::var_os("BOARD_UPRIGHT"), q.outline_from(view)) {
        // In a headset the quad is a plane in the room: its picture is seen in perspective on it.
        (_, Some(outline)) if q.world_source || VR.load(std::sync::atomic::Ordering::Relaxed) => orbiters_translate::paint::on_outline(&p.rgba, p.width, p.height, &outline),
        (None, Some(outline)) => orbiters_translate::paint::slanted_cover(&outline).and_then(|o| orbiters_translate::paint::on_outline(&p.rgba, p.width, p.height, &o)),
        _ => None,
    };
    let (at, size, premultiplied) = match warped {
        Some(w) => w,
        None => {
            let [x0, y0, rw, rh] = rect;
            let size = [rw.round().max(1.0) as u32, rh.round().max(1.0) as u32];
            ([x0.round() as i32, y0.round() as i32], size, scaled(&p.rgba, p.width, p.height, size))
        }
    };
    let mut mine = std::collections::HashSet::new();
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (ox, oy) = (at[0] + x as i32, at[1] + y as i32);
            if ox < 0 || oy < 0 || ox >= over.width as i32 || oy >= over.height as i32 {
                continue;
            }
            let s = ((y * size[0] + x) * 4) as usize;
            let a = premultiplied[s + 3] as f32 / 255.0;
            let m = (oy as u32 * over.width + ox as u32) as usize;
            for k in 0..3 {
                over.rgba[m * 4 + k] = (premultiplied[s + k] as f32 + over.rgba[m * 4 + k] as f32 * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
            }
            alpha[m] = alpha[m].max(a);
            if a > 0.6 {
                mine.insert(m);
            }
        }
    }
    let lo = [at[0] as f32, at[1] as f32];
    Some(([lo[0], lo[1], size[0] as f32, size[1] as f32], mine))
}

/// Nearest-sample scaling to premultiplied RGBA (the board's stand-in for the desktop's bilinear one).
fn scaled(rgba: &[u8], w: u32, h: u32, to: [u32; 2]) -> Vec<u8> {
    let mut out = vec![0u8; (to[0] * to[1] * 4) as usize];
    for y in 0..to[1] {
        for x in 0..to[0] {
            let (px, py) = ((((x as f32 + 0.5) / to[0] as f32 * w as f32) as u32).min(w - 1), (((y as f32 + 0.5) / to[1] as f32 * h as f32) as u32).min(h - 1));
            let s = ((py * w + px) * 4) as usize;
            let a = rgba[s + 3] as f32 / 255.0;
            let o = ((y * to[0] + x) * 4) as usize;
            for k in 0..3 {
                out[o + k] = (rgba[s + k] as f32 * a).round() as u8;
            }
            out[o + 3] = rgba[s + 3];
        }
    }
    out
}

fn similar(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().filter(|c| !c.is_whitespace()).collect(), b.chars().filter(|c| !c.is_whitespace()).collect());
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    // Longest common subsequence against the longer.
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..a.len() {
        for j in 0..b.len() {
            dp[i + 1][j + 1] = if a[i] == b[j] { dp[i][j] + 1 } else { dp[i][j + 1].max(dp[i + 1][j]) };
        }
    }
    dp[a.len()][b.len()] as f32 / a.len().max(b.len()) as f32
}

/// The scenario's own picture read the desktop's way with the translator built in, before and after.
fn real(s: &Scenario, view: &EyeView, out: &std::path::Path, looks: usize) -> anyhow::Result<()> {
    let sign = s.sign.clone().expect("a sign");
    let before = render_eye(view, s.size, &|_| [4, 4, 6], &[sign]);
    before.save_png(&out.join(format!("{}-before.png", s.name)))?;
    let watch = orbiters_translate::builtin::ModelWatch::default();
    let mut core = Core::new(Some(Engine::load(2)?), Box::new(orbiters_translate::builtin::Lazy::new(4, watch)), Reader { target: "en".into(), reads: vec![] });
    (core.tracker.snap, core.sized_as_read, core.log_text) = (true, true, true);
    core.know_labels();
    let clock = std::time::Instant::now();
    let gaze: (V3, V3) = ([0.0; 3], [0.0, 0.0, -1.0]);
    let mut scene = None;
    for k in 0..looks.max(4) {
        let rgba = before.view();
        let look = Look { pair: Pair { pictures: [rgba, rgba], from: [[0, 0]; 2], views: [*view, *view] }, area: [0, 0, s.size[0], s.size[1]], shown: &[], zoom: None };
        let (read, timings) = core.engine.as_mut().unwrap().read(&look)?;
        scene = Some(core.follow(clock.elapsed().as_secs_f64(), &look, read, timings, gaze));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(if k == 1 { 25 } else { 1 });
        while std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if let Some(polled) = core.poll(clock.elapsed().as_secs_f64(), gaze) {
                scene = Some(polled);
            }
        }
    }
    let scene = scene.unwrap();
    let mut after = before.clone();
    let mut alpha = vec![0f32; (s.size[0] * s.size[1]) as usize];
    for q in &scene.quads {
        draw_quad(&mut after, q, view, &mut alpha);
    }
    after.save_png(&out.join(format!("{}-after.png", s.name)))?;
    println!("== {}: {} lines followed, {} translated", s.name, scene.lines, scene.quads.len());
    for t in &core.tracker.tracks {
        let at = |corners: [V3; 4]| corners.iter().filter_map(|c| view.project(*c)).map(|c| format!("{:.0},{:.0}", c[0], c[1])).collect::<Vec<_>>().join(" ");
        println!("  {:?}: {} clear {:?}", t.text, at(t.placed.corners()), t.clear[0]);
        if let Some(q) = scene.quads.iter().find(|q| q.track == t.id) {
            println!("      its translation: {}", at(orbiters_translate::place::Placed { pose: q.pose, width: q.width, height: q.height, measured: false, distance: 0.0 }.corners()));
        }
    }
    for l in core.log.iter().filter(|l| l.starts_with("into ")) {
        println!("  {l}");
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.first().expect("an output folder"));
    std::fs::create_dir_all(&out)?;
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let looks: usize = opt("--looks").map_or(12, |v| v.parse().unwrap());
    let scale: f32 = opt("--scale").map_or(1.0, |v| v.parse().unwrap());
    let only = opt("--only");
    let size = [(1660.0 * scale) as u32, (940.0 * scale) as u32];
    let lens = Lens::new(size, FOV_DEFAULT_DEG);
    let view = lens.view(Pose::default());
    // The board 2.2 m ahead turned 35 degrees and a little below the eyes, about 1.9 m wide: as in Enzo's camera picture.
    let angled = Sign {
        picture: Picture::new(1, 1, [0; 4]),
        pose: geometry::compose(&geometry::rotation([0.0, 1.0, 0.0], (-35f32).to_radians(), [0.15, -0.05, -2.3]), &geometry::rotation([1.0, 0.0, 0.0], (4f32).to_radians(), [0.0; 3])),
        width: 1.9,
    };
    let vr = args.iter().any(|a| a == "--vr");
    VR.store(vr, std::sync::atomic::Ordering::Relaxed);
    // Straight ahead, 1.25 m away (it fills the view about as the flat picture does), its middle a little below the eyes.
    let front = Sign { pose: geometry::rotation([0.0, 1.0, 0.0], 0.0, [0.0, -0.05, -1.25]), ..angled.clone() };
    let scenarios = if vr {
        vec![Scenario { name: "vr-front", size, sign: Some(front) }, Scenario { name: "vr-angled", size, sign: Some(angled) }]
    } else {
        vec![Scenario { name: "flat", size, sign: None }, Scenario { name: "angled", size, sign: Some(angled) }]
    };
    // The two eyes: 64 mm apart, the left one's picture is the one scored.
    let eyes = [-0.032f32, 0.032].map(|x| {
        let mut v = view;
        v.eye[0][3] += x;
        v
    });
    if args.iter().any(|a| a == "--log") {
        let side = |yaw: f32, at: V3| Sign { picture: log_board(), pose: geometry::rotation([0.0, 1.0, 0.0], yaw.to_radians(), at), width: 2.2 };
        for (name, sign) in [("log-front", side(0.0, [0.0, 0.0, -2.0])), ("log-side", side(-48.0, [0.55, 0.1, -2.3]))] {
            let s = Scenario { name, size, sign: Some(sign) };
            real(&s, &view, &out, looks)?;
        }
        return Ok(());
    }
    let texture = board(None, false);
    let masks: Vec<Picture> = (0..LINES.len()).map(|i| board(Some(i), true)).collect();
    let mut engine = Some(Engine::load(2)?);
    for s in scenarios.iter().filter(|s| only.as_deref().is_none_or(|o| s.name.ends_with(o))) {
        let view = if vr { eyes[0] } else { view };
        let before = shot(s, &view, texture.clone(), [205, 186, 160]);
        let right = vr.then(|| shot(s, &eyes[1], texture.clone(), [205, 186, 160]));
        before.save_png(&out.join(format!("{}-before.png", s.name)))?;
        let line_masks: Vec<Picture> = masks.iter().map(|m| shot(s, &view, m.clone(), [0; 3])).collect();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut core = Core::new(engine.take(), Box::new(Table(asked.clone())), Reader { target: "en".into(), reads: vec![] });
        let clock = std::time::Instant::now();
        let mut scene = None;
        let (mut read_ms, mut reads) = (0.0f64, 0usize);
        for k in 0..looks {
            let rgba = before.view();
            let other = right.as_ref().map_or(rgba, |r| r.view());
            let area = [size[0] * 2 / 100, size[1] * 7 / 100, size[0] * 96 / 100, size[1] * 89 / 100];
            let zoom = (area[2] > 1500 && k % 2 == 0).then(|| {
                let side = 960.min(area[2]).min(area[3]);
                [size[0] / 2 - side / 2, size[1] / 2 - side / 2, side, side]
            });
            let views = if vr { eyes } else { [view, view] };
            let look = Look { pair: Pair { pictures: [rgba, other], from: [[0, 0]; 2], views }, area, shown: &[], zoom };
            let t = std::time::Instant::now();
            let (read, timings) = if vr {
                // As the overlay reads the world: the lines shown are settled rows, checked again on the same pair.
                let opened: Vec<u64> = scene.as_ref().map_or_else(Vec::new, |s: &orbiters_translate::core::Scene| s.quads.iter().map(|q| q.track).collect());
                let settled: Vec<_> = opened.iter().filter_map(|id| core.tracker.get(*id).map(|t| (t.placed, t.key.clone()))).collect();
                let exposed = orbiters_translate::pipeline::exposed_spellings(&core.tracker, &look, &opened);
                core.engine.as_mut().unwrap().read_known_rows(&look, &settled, None, &exposed)?
            } else {
                core.engine.as_mut().unwrap().read(&look)?
            };
            read_ms += t.elapsed().as_secs_f64() * 1000.0;
            reads += 1;
            let now = clock.elapsed().as_secs_f64();
            let gaze: (V3, V3) = ([0.0; 3], [0.0, 0.0, -1.0]);
            scene = Some(core.follow(now, &look, read, timings, gaze));
            // The translator answers on its own thread.
            std::thread::sleep(std::time::Duration::from_millis(150));
            if let Some(polled) = core.poll(clock.elapsed().as_secs_f64(), gaze) {
                scene = Some(polled);
            }
        }
        let scene = scene.unwrap();
        let mut after = before.clone();
        let mut alpha = vec![0f32; (size[0] * size[1]) as usize];
        let mut drawn: Vec<(std::collections::HashSet<usize>, String)> = Vec::new();
        // What drawing the slanted lines along their outlines costs the desktop (the pictures a look's windows get).
        let slanted: Vec<_> = scene.quads.iter().filter_map(|q| q.outline_from(&view).and_then(|o| orbiters_translate::paint::slanted_cover(&o)).map(|o| (q, o))).collect();
        let t = std::time::Instant::now();
        let pixels: usize = slanted.iter().filter_map(|(q, o)| orbiters_translate::paint::on_outline(&q.picture.rgba, q.picture.width, q.picture.height, o)).map(|(_, s, _)| (s[0] * s[1]) as usize).sum();
        println!("drawing {} slanted windows along their outlines ({pixels} pixels): {:.2} ms", slanted.len(), t.elapsed().as_secs_f64() * 1000.0);
        for q in &scene.quads {
            if std::env::var_os("BOARD_DUMP").is_some() {
                let picture = Picture { width: q.picture.width, height: q.picture.height, rgba: q.picture.rgba.clone() };
                picture.save_png(&out.join(format!("{}-quad-{}.png", s.name, q.track)))?;
            }
            let Some((rect, mine)) = draw_quad(&mut after, q, &view, &mut alpha) else { continue };
            let source = core.tracker.get(q.track).map_or_else(String::new, |t| t.text.clone());
            if let Some(t) = core.tracker.get(q.track) {
                let p = &t.placed;
                let corners: Vec<String> = p.corners().iter().filter_map(|c| view.project(*c)).map(|c| format!("{:.0},{:.0}", c[0], c[1])).collect();
                let qc: Vec<String> = orbiters_translate::place::Placed { pose: q.pose, width: q.width, height: q.height, measured: false, distance: 0.0 }.corners().iter().filter_map(|c| view.project(*c)).map(|c| format!("{:.0},{:.0}", c[0], c[1])).collect();
                let o = view.project(geometry::origin(&q.pose)).unwrap_or_default();
                println!("  quad corners {qc:?} centre {:.0},{:.0}", o[0], o[1]);
                println!("  quad {:?}: source {:.3} x {:.3} m at {:.2} m ({:?}), quad {:.3} x {:.3} at {:.2} m, window {:?}, texture {} x {}", t.text, p.width, p.height, geometry::norm(p.centre()), corners, q.width, q.height, geometry::norm(geometry::origin(&q.pose)), rect.map(|v| v.round()), q.picture.width, q.picture.height);
            }
            drawn.push((mine, source));
        }
        after.save_png(&out.join(format!("{}-after.png", s.name)))?;
        // Each line scored by its own letters' pixels.
        let (mut readable, mut full, mut half, mut untouched, mut wrong) = (0, 0, 0, 0, 0);
        // The same counts for lines whose letters are at least 8 px high (smaller, a person hardly reads them either).
        let mut big = [0usize; 4];
        println!("== {} ({} x {}): {} quads, {} lines followed, reading {:.0} ms a look", s.name, size[0], size[1], scene.quads.len(), scene.lines, read_ms / reads as f64);
        for (i, (text, _, letters, _)) in LINES.iter().enumerate() {
            let m = &line_masks[i];
            let ink: Vec<usize> = (0..(size[0] * size[1]) as usize).filter(|&p| m.rgba[p * 4] > 96).collect();
            if ink.is_empty() {
                continue;
            }
            let covered = ink.iter().filter(|&&p| alpha[p] > 0.6).count() as f32 / ink.len() as f32;
            let rows = |f: &dyn Fn(usize) -> u32| ink.iter().map(|&p| f(p)).fold((u32::MAX, 0), |(a, b), v| (a.min(v), b.max(v)));
            let (y0, y1) = rows(&|p| p as u32 / size[0]);
            let (x0, x1) = rows(&|p| p as u32 % size[0]);
            let on: Vec<&String> = drawn
                .iter()
                .filter(|(mine, _)| ink.iter().filter(|p| mine.contains(p)).count() as f32 > 0.05 * ink.len() as f32)
                .map(|(_, t)| t)
                .collect();
            let needs = orbiters_translate::language::needs_translating(text, "en", &[]);
            let tall = y1 + 1 - y0 >= 8;
            let verdict = if !needs {
                if covered > 0.02 { wrong += 1; "WRONGLY COVERED" } else { "left (right)" }
            } else {
                readable += 1;
                big[0] += usize::from(tall);
                if covered >= 0.97 && on.len() == 1 && similar(on[0], text) >= 0.8 {
                    full += 1;
                    big[1] += usize::from(tall);
                    "FULL"
                } else if covered <= 0.02 {
                    untouched += 1;
                    big[3] += usize::from(tall);
                    "untouched"
                } else {
                    half += 1;
                    big[2] += usize::from(tall);
                    "HALF"
                }
            };
            println!("  {:<34} {:>4.0}px (ink {}..{} x {}..{}) covered {:>5.1}% by {:?}: {verdict}", text, letters * scale, x0, x1, y0, y1, covered * 100.0, on);
        }
        println!("  -> {readable} to translate: {full} full, {half} half covered, {untouched} untouched; {wrong} lines to leave touched");
        println!("  -> of them {} with letters 8 px or more: {} full, {} half covered, {} untouched", big[0], big[1], big[2], big[3]);
        let asked = asked.lock().unwrap();
        println!("  asked the translator: {:?}", *asked);
        if args.iter().any(|a| a == "--tracks") {
            for t in &core.tracker.tracks {
                println!("  track {} {:?} sightings {} settled {} measured {}", t.id, t.text, t.sightings, t.settled(), t.placed.measured);
            }
            for l in core.log.iter().filter(|l| !l.starts_with("read:") && !l.starts_with("followed:")) {
                println!("  log: {l}");
            }
        }
        engine = core.engine.take();
    }
    Ok(())
}
