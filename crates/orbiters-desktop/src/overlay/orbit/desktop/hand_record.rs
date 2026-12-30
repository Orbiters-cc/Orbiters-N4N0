//! `--hand-screen-record <folder> --pid <VRChat's process> [--tag <id>] [--pictures <n>] <name>:<seconds> …`, a developer's command (batch 1292): writes down where the
//! card on the avatar's screen is in every picture of VRChat's window, one movement after another, and keeps some of the pictures for the tests that need no VRChat.
//! Nothing is drawn over the game, and nothing is sent to it.
//!
//! In the folder: `<name>.csv`, a line for each picture (when Windows made it and when it was read, in 100 ns; how long the look took, in µs; the eight numbers
//! of the corners, in the window's pixels, or none), and `<name>-<n>.png`, every `n`th picture made smaller, grey, whole.

use super::super::desk_shared::hand::{Card, Target};
use super::capture::{Ask, Capture};
use super::{client_size, init_dpi_and_winrt, is_vrchat_window, Gpu};
use crate::hand_player::quad5::Luma;
use anyhow::{bail, ensure, Context as _};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

/// Time to read what comes next and get ready for it.
const READY: Duration = Duration::from_secs(5);
/// Kept of one movement at most, whatever was asked.
const MOST_PICTURES: usize = 120;

#[derive(Debug, PartialEq)]
struct Order {
    folder: PathBuf,
    pid: u32,
    tag: Option<u8>,
    every: u32,
    movements: Vec<(String, u32)>,
}

impl Order {
    fn of(args: &[String]) -> anyhow::Result<Self> {
        let mut args = args.iter();
        let folder = PathBuf::from(args.next().context("the folder to write to")?);
        let (mut pid, mut tag, mut every, mut movements) = (None, None, 6, Vec::new());
        while let Some(word) = args.next() {
            match word.as_str() {
                "--pid" => pid = Some(args.next().context("--pid <process>")?.parse()?),
                "--tag" => tag = Some(args.next().context("--tag <id>")?.parse()?),
                "--pictures" => every = args.next().context("--pictures <n>")?.parse()?,
                movement => {
                    let (name, seconds) = movement.rsplit_once(':').context("<name>:<seconds>")?;
                    ensure!(!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'), "a movement's name is a file's: {name}");
                    let seconds: u32 = seconds.parse()?;
                    ensure!((1..=60).contains(&seconds), "1 to 60 seconds each");
                    movements.push((name.to_owned(), seconds));
                }
            }
        }
        ensure!(!movements.is_empty(), "no movement asked");
        Ok(Self { folder, pid: pid.context("--pid <VRChat's process>")?, tag, every, movements })
    }
}

/// One line of a movement's file.
fn line(made: i64, read: i64, took: Duration, card: Option<&Card>) -> String {
    let mut out = format!("{made},{read},{}", took.as_micros()); // i18n: not shown (a file's line)
    match card {
        Some(card) => card.corners.iter().flatten().for_each(|v| {
            let _ = write!(out, ",{v:.2}");
        }),
        None => out.push_str(",,,,,,,,"),
    }
    out
}

fn window_of(pid: u32) -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;
    let mut last = None;
    // SAFETY: plain queries over the desktop's windows; none after the last ends it.
    while let Ok(hwnd) = unsafe { FindWindowExW(None, last, windows::core::w!("UnityWndClass"), None) } {
        if is_vrchat_window(hwnd, pid) {
            return Some(hwnd);
        }
        last = Some(hwnd);
    }
    None
}

fn keep(path: &Path, image: &Luma) -> anyhow::Result<()> {
    let picture = image::GrayImage::from_raw(image.width as u32, image.height as u32, image.pixels.clone()).context("a picture")?;
    picture.save(path)?;
    Ok(())
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let order = Order::of(args)?;
    std::fs::create_dir_all(&order.folder)?;
    init_dpi_and_winrt();
    let window = window_of(order.pid).context("this process has no VRChat window")?;
    let gpu = Gpu::new()?;
    let mut capture = Capture::new(window, &gpu)?;
    for (n, (name, seconds)) in order.movements.iter().enumerate() {
        println!("{}/{} next: {name}, {seconds} s", n + 1, order.movements.len());
        std::thread::sleep(READY);
        println!("  now");
        let client = client_size(window);
        let target = Target { session: 1, window: window.0 as usize as u32, tag: order.tag, client, recording: true };
        let ask = Ask {
            window: window.0 as isize,
            pid: order.pid,
            client,
            menus: false,
            menu_every: Duration::ZERO,
            looks: Default::default(),
            capture: 0,
            camera: false,
            shown: None,
            open: false,
            hand: Some(target),
        };
        let (mut lines, mut kept, mut pictures, mut there) = (vec![format!("made,read,took_us,x0,y0,x1,y1,x2,y2,x3,y3 # {} x {}", client.x, client.y)], 0, 0_u32, 0_u32); // i18n: not shown (a file's line)
        let mut saves = Vec::new();
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(u64::from(*seconds)) {
            let at = Instant::now();
            let Some(looked) = capture.look(window, &ask, false, false) else {
                if !is_vrchat_window(window, order.pid) {
                    bail!("VRChat's window is gone");
                }
                std::thread::sleep(Duration::from_millis(1));
                continue;
            };
            let took = at.elapsed();
            let read = (super::super::desk_translate::timing::seconds() * 1e7) as i64;
            lines.push(line(looked.made, read, took, looked.hand.as_ref().map(|(_, card)| card)));
            there += u32::from(looked.hand.is_some());
            if order.every > 0 && pictures % order.every == 0 && kept < MOST_PICTURES {
                if let Some(image) = capture.small_picture() {
                    saves.push((order.folder.join(format!("{name}-{pictures}.png")), image));
                    kept += 1;
                }
            }
            pictures += 1;
        }
        std::fs::write(order.folder.join(format!("{name}.csv")), lines.join("\n"))?;
        // Written after the movement, so that the disk is not in its times.
        for (path, image) in saves {
            keep(&path, &image)?;
        }
        println!("  {pictures} pictures in {seconds} s, the card in {there}, {kept} kept");
    }
    println!("done: {}", order.folder.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_names_the_game_and_its_movements_and_a_line_has_as_many_fields_with_the_card_as_without() {
        let words = |s: &str| s.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let order = Order::of(&words("out --pid 12 --tag 72 --pictures 3 stand:10 small-window:8")).unwrap();
        assert_eq!(order, Order { folder: "out".into(), pid: 12, tag: Some(72), every: 3, movements: vec![("stand".into(), 10), ("small-window".into(), 8)] });
        for wrong in ["out stand:10", "out --pid 12", "out --pid 12 stand:0", "out --pid 12 ../stand:5", "out --pid 12 stand"] {
            assert!(Order::of(&words(wrong)).is_err(), "{wrong}");
        }
        let card = Card { corners: [[1., 2.], [3., 4.], [5., 6.], [7., 8.25]], room: None };
        let (with, without) = (line(5, 6, Duration::from_micros(7), Some(&card)), line(5, 6, Duration::from_micros(7), None));
        assert_eq!(with, "5,6,7,1.00,2.00,3.00,4.00,5.00,6.00,7.00,8.25");
        assert_eq!(with.split(',').count(), without.split(',').count());
    }
}
