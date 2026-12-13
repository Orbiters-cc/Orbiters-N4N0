//! The window's background painted for the menus beside VRChat, in a process of its own (batch 1213, the overlay's memory).
//!
//! The menus lay a copy of the desktop window's background under their sheets, and the SteamVR dashboard's tab one too, drawn by the
//! window's own code ([`crate::appearance::still`], [`crate::appearance::Opening`]) on a DX12 device of wgpu. Made in the overlay's process,
//! that device pinned the graphics driver's DX12 half there for good, beside the D3D11 device the overlay already holds: some 63 MB of
//! private memory and 115 MB committed, for one picture (ram-study, batch 1213). Here it is made by this same program started as a helper
//! (`--paint-ground`), which gives the pictures back over a pipe and ends: the overlay keeps the pictures alone.
//!
//! One request a line on the helper's input (JSON), one picture back on its output for each `still` and `next`:
//! - `{"still": Ask}`: the background at rest;
//! - `{"open": Ask}`: its opening from its first frame (nothing back), then `{"next": t}`: its frame `t` seconds in, and whether it is the last.
//!
//! A picture is a header of four little-endian `u32` (width, height, last or not, the brightest the words lie on: `0x01RRGGBB`, or 0 for
//! none) and its RGBA bytes. A width of 0 is an error: a `u32` length and its words follow. The helper ends when its input does.

use crate::appearance::Still;
use egui::Color32;
use orbiters_core::appearance::AppearanceSettings;
use orbiters_ui::glow::Mood;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// The argument that starts this program as the helper.
pub const ARGUMENT: &str = "--paint-ground";

/// What is asked for: the look, its glow's mood, the size in pixels and pixels a point.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ask {
    pub look: AppearanceSettings,
    pub mood: u8,
    pub px: [u32; 2],
    pub ppp: f32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Request {
    Still(Ask),
    Open(Ask),
    Next(f64),
}

fn mood_number(mood: Mood) -> u8 {
    match mood {
        Mood::Idle => 0,
        Mood::Recording => 1,
        Mood::Importing => 2,
    }
}

fn mood_of(n: u8) -> Mood {
    match n {
        1 => Mood::Recording,
        2 => Mood::Importing,
        _ => Mood::Idle,
    }
}

/// The ram study's last helper started (`--mode best-look`).
#[cfg(feature = "ram-study")]
pub(crate) static STUDY_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A helper started, and the pipes to it. Ended when let go of.
pub struct Helper {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Helper {
    /// Starts one for a still now and then, below the person's work. Its window-less process gets the device the pictures are drawn on, at the
    /// first picture asked for.
    pub fn start() -> anyhow::Result<Self> {
        Self::start_as(false)
    }

    /// Starts one for the openings someone watches: at the priority of the app's own work, or a game that takes every core (VRChat does) leaves it
    /// a frame now and then and the opening stutters.
    pub fn for_openings() -> anyhow::Result<Self> {
        Self::start_as(true)
    }

    fn start_as(watched: bool) -> anyhow::Result<Self> {
        // A test's program is no helper: a live test names the app's (`ORBITERS_GROUND_HELPER`).
        #[cfg(test)]
        let program = std::env::var_os("ORBITERS_GROUND_HELPER").map(std::path::PathBuf::from).ok_or_else(|| anyhow::anyhow!("ORBITERS_GROUND_HELPER"))?;
        #[cfg(not(test))]
        let program = std::env::current_exe()?;
        let mut command = Command::new(program);
        command.arg(ARGUMENT).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console for it; a still is drawn below the person's work.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
            command.creation_flags(CREATE_NO_WINDOW | if watched { 0 } else { BELOW_NORMAL_PRIORITY_CLASS });
        }
        let mut child = command.spawn()?;
        #[cfg(feature = "ram-study")]
        STUDY_PID.store(child.id(), std::sync::atomic::Ordering::Relaxed);
        let input = child.stdin.take();
        let output = BufReader::with_capacity(1 << 16, child.stdout.take().ok_or_else(|| anyhow::anyhow!("no output from the helper"))?); // i18n: not shown (a log's line)
        Ok(Helper { child, input, output })
    }

    fn send(&mut self, request: &Request) -> anyhow::Result<()> {
        let input = self.input.as_mut().ok_or_else(|| anyhow::anyhow!("the helper's input is closed"))?; // i18n: not shown (a log's line)
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        input.write_all(&line)?;
        input.flush()?;
        Ok(())
    }

    /// The background at rest, as [`crate::appearance::still`] makes it.
    pub fn still(&mut self, look: &AppearanceSettings, mood: Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<Still> {
        self.send(&Request::Still(Ask { look: look.clone(), mood: mood_number(mood), px, ppp }))?;
        Ok(read_picture(&mut self.output)?.0)
    }

    /// Its opening from its first frame ([`crate::appearance::Opening`]).
    pub fn open(&mut self, look: &AppearanceSettings, mood: Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<()> {
        self.send(&Request::Open(Ask { look: look.clone(), mood: mood_number(mood), px, ppp }))
    }

    /// Asks for the opening's frame `t` seconds in, without waiting for it: the helper draws it while the frame before is being used ([`Helper::frame`] reads it).
    pub fn ask(&mut self, t: f64) -> anyhow::Result<()> {
        self.send(&Request::Next(t))
    }

    /// The opening's frame `t` seconds in, and whether it is its last.
    pub fn next(&mut self, t: f64) -> anyhow::Result<(Still, bool)> {
        self.ask(t)?;
        self.frame()
    }

    /// The frame asked for first and not read yet, and whether it is the opening's last.
    pub fn frame(&mut self) -> anyhow::Result<(Still, bool)> {
        read_picture(&mut self.output)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // Its input closed, it ends by itself; it is not waited for if it does not.
        self.input = None;
        for _ in 0..20 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One picture of the background at rest, by a helper started for it and ended after it. Blocking: on a thread of its own.
pub fn still(look: &AppearanceSettings, mood: Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<Still> {
    Helper::start()?.still(look, mood, px, ppp)
}

fn write_picture(out: &mut impl Write, still: &Still, last: bool) -> std::io::Result<()> {
    let ground = still.ground.map_or(0, |c| 0x0100_0000 | (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32);
    for n in [still.px[0], still.px[1], last as u32, ground] {
        out.write_all(&n.to_le_bytes())?;
    }
    out.write_all(&still.rgba)?;
    out.flush()
}

fn write_error(out: &mut impl Write, e: &anyhow::Error) -> std::io::Result<()> {
    let words = format!("{e:#}");
    for n in [0u32, 0, 0, 0, words.len() as u32] {
        out.write_all(&n.to_le_bytes())?;
    }
    out.write_all(words.as_bytes())?;
    out.flush()
}

fn read_u32(input: &mut impl Read) -> anyhow::Result<u32> {
    let mut b = [0u8; 4];
    input.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

/// The largest picture there may be: a sheet at 4K and a little more. Anything bigger is not believed.
const MOST_PIXELS: u64 = 4096 * 4096;

fn read_picture(input: &mut impl Read) -> anyhow::Result<(Still, bool)> {
    let (w, h, last, ground) = (read_u32(input)?, read_u32(input)?, read_u32(input)?, read_u32(input)?);
    if w == 0 {
        let len = read_u32(input)?.min(1 << 16) as usize;
        let mut words = vec![0u8; len];
        input.read_exact(&mut words)?;
        anyhow::bail!("{}", String::from_utf8_lossy(&words)); // i18n: not shown (a log's line)
    }
    anyhow::ensure!(h > 0 && w as u64 * h as u64 <= MOST_PIXELS, "a picture of {w}x{h}"); // i18n: not shown (a log's line)
    let mut rgba = vec![0u8; w as usize * h as usize * 4];
    input.read_exact(&mut rgba)?;
    let ground = (ground >> 24 == 1).then(|| Color32::from_rgb((ground >> 16) as u8, (ground >> 8) as u8, ground as u8));
    Ok((Still { rgba, px: [w, h], ground }, last != 0))
}

/// `--paint-ground`: this program as the helper. Answers what its input asks until it ends.
pub fn serve() -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut out = std::io::BufWriter::with_capacity(1 << 16, std::io::stdout().lock());
    let mut opening: Option<crate::appearance::Opening> = None;
    let mut no_opening = String::from("no opening was started"); // i18n: not shown (a log's line)
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                write_error(&mut out, &anyhow::anyhow!("{e}"))?;
                continue;
            }
        };
        match request {
            Request::Still(ask) => match crate::appearance::still(&ask.look, mood_of(ask.mood), ask.px, ask.ppp) {
                Ok(still) => write_picture(&mut out, &still, true)?,
                Err(e) => write_error(&mut out, &e)?,
            },
            Request::Open(ask) => match opening.as_mut() {
                // The device of the last one, kept: a new one costs some hundreds of milliseconds.
                Some(o) => o.restart(&ask.look, ask.px, ask.ppp),
                None => match crate::appearance::Opening::new(&ask.look, mood_of(ask.mood), ask.px, ask.ppp) {
                    Ok(o) => opening = Some(o),
                    // Said at the next frame asked for.
                    Err(e) => no_opening = format!("{e:#}"),
                },
            },
            Request::Next(t) => match opening.as_mut().map(|o| o.next(t)) {
                Some(Ok((still, last))) => write_picture(&mut out, &still, last)?,
                Some(Err(e)) => write_error(&mut out, &e)?,
                None => write_error(&mut out, &anyhow::anyhow!("{no_opening}"))?,
            },
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the helper writes is read back as it was: a picture with its brightest, the last frame's mark, and an error's words.
    #[test]
    fn a_picture_and_an_error_go_through_the_pipe_as_they_were() {
        let still = Still { rgba: (0..3 * 2 * 4).map(|i| i as u8).collect(), px: [3, 2], ground: Some(Color32::from_rgb(10, 20, 30)) };
        let mut pipe = Vec::new();
        write_picture(&mut pipe, &still, true).unwrap();
        write_picture(&mut pipe, &Still { ground: None, ..Still { rgba: still.rgba.clone(), px: still.px, ground: None } }, false).unwrap();
        write_error(&mut pipe, &anyhow::anyhow!("no device")).unwrap();
        let mut input = &pipe[..];
        let (a, last) = read_picture(&mut input).unwrap();
        assert_eq!((a.rgba, a.px, a.ground, last), (still.rgba.clone(), [3, 2], Some(Color32::from_rgb(10, 20, 30)), true));
        let (b, last) = read_picture(&mut input).unwrap();
        assert_eq!((b.ground, last), (None, false));
        assert_eq!(read_picture(&mut input).err().map(|e| e.to_string()).as_deref(), Some("no device"));
        assert!(input.is_empty());
    }

    /// A header that says more than a sheet could be is not believed (nothing is allocated for it).
    #[test]
    fn an_impossible_size_is_refused() {
        let mut pipe = Vec::new();
        for n in [100_000u32, 100_000, 0, 0] {
            pipe.extend(n.to_le_bytes());
        }
        assert!(read_picture(&mut &pipe[..]).is_err());
    }

    #[test]
    fn requests_are_one_line_each() {
        let ask = Ask { look: AppearanceSettings::default(), mood: 0, px: [704, 446], ppp: 1.0 };
        for r in [Request::Still(ask.clone()), Request::Open(ask), Request::Next(0.5)] {
            let line = serde_json::to_string(&r).unwrap();
            assert!(!line.contains('\n'));
            assert!(serde_json::from_str::<Request>(&line).is_ok());
        }
    }
}
