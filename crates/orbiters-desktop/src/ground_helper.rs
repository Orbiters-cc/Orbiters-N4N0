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
//! - `{"open": Ask}`: its opening from its first frame (nothing back), then `{"next": t}`: its frame `t` seconds in, and where it is
//!   ([`At`]: coming in, at rest, or come in and going on moving where `Ask::moving` asked for that).
//!
//! A picture is a header of four little-endian `u32` (width, height, where the opening is: 0 coming in, 1 at rest or a still, 2 moving on; the
//! brightest the words lie on: `0x01RRGGBB`, or 0 for none) and its RGBA bytes. A width of 0 is an error: a `u32` length and its words follow. The helper ends when its input does.

use crate::appearance::Still;
use egui::Color32;
use orbiters_core::appearance::AppearanceSettings;
use orbiters_ui::glow::Mood;
use serde::{Deserialize, Serialize};
use orbiters_core::locks::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The argument that starts this program as the helper.
pub const ARGUMENT: &str = "--paint-ground";

/// What is asked for: the look, its glow's mood, the size in pixels and pixels a point; for an opening, whether it goes on moving once it has come in.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ask {
    pub look: AppearanceSettings,
    pub mood: u8,
    pub px: [u32; 2],
    pub ppp: f32,
    #[serde(default)]
    pub moving: bool,
}

/// Where an opening is at a frame: coming in, at rest (its last frame), or come in and going on moving (one kept moving: [`Helper::open_moving`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Coming,
    Rest,
    Moving,
}

impl At {
    fn number(self) -> u32 {
        match self {
            At::Coming => 0,
            At::Rest => 1,
            At::Moving => 2,
        }
    }

    fn of(n: u32) -> At {
        match n {
            0 => At::Coming,
            2 => At::Moving,
            _ => At::Rest,
        }
    }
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

/// How long a helper just started has to give its first picture: the process, its GPU device and the picture (1.4 to 3.7 s in a release build on a
/// loaded machine, about 14 s in a debug build). Past it, it is ended.
pub const FIRST_ANSWER: Duration = Duration::from_secs(30);
/// How long it has for any later picture, or to take what it is asked: a frame takes it some milliseconds. Past it, it is ended.
pub const ANSWER: Duration = Duration::from_secs(10);
/// How long a helper let go of has to end by itself (its input closed) before it is ended.
const GRACE: Duration = Duration::from_millis(200);

/// What a helper runs as, for the watch that ends it: its process, or a test's stand-in.
pub trait Stop: Send {
    /// Ends it: its pipes close, and whatever waits on them is let go.
    fn kill(&mut self);
    /// Whether it has ended.
    fn ended(&mut self) -> bool;
    /// Waits for it once it is ended (its process's record goes).
    fn reap(&mut self) {}
}

impl Stop for Child {
    fn kill(&mut self) {
        let _ = Child::kill(self);
    }
    fn ended(&mut self) -> bool {
        matches!(self.try_wait(), Ok(Some(_)))
    }
    fn reap(&mut self) {
        let _ = self.wait();
    }
}

/// What is left of a helper once its watch has it ended.
struct Reaped;

impl Stop for Reaped {
    fn kill(&mut self) {}
    fn ended(&mut self) -> bool {
        true
    }
}

/// What a helper's watch knows: until when it may take to answer, whether it was ended for taking longer, and whether it was let go of.
struct Watched {
    due: Option<(Instant, Duration)>,
    ended_after: Option<Duration>,
    gone: bool,
    process: Box<dyn Stop>,
}

/// A thread of its own for each helper (review of nightly.64, R2: a helper stuck in its GPU device, or one that wrote half a frame and kept its output
/// open, held the thread that waited on it for ever, and with it every picture and opening of the session; its end was in `Drop`, which that thread
/// never reached). The watch ends the helper once an answer is late, which closes its pipes and lets the waiting thread go with an error; and when the
/// helper is let go of, it ends it after [`GRACE`] if it has not ended by itself, without holding up whoever let it go.
struct Watch {
    state: Mutex<Watched>,
    wake: Condvar,
}

impl Watch {
    fn start(process: Box<dyn Stop>) -> Arc<Watch> {
        let watch = Arc::new(Watch { state: Mutex::new(Watched { due: None, ended_after: None, gone: false, process }), wake: Condvar::new() });
        let looking = watch.clone();
        let spawned = std::thread::Builder::new().name("ground helper watch".into()).spawn(move || looking.run()); // i18n: not shown (a thread's name)
        if spawned.is_err() {
            // No watch: it is ended when let go of, as before.
            watch.state.locked().gone = true;
        }
        watch
    }

    fn run(&self) {
        let mut state = self.state.locked();
        loop {
            if state.gone {
                // Out of the lock: whoever lets it go, or asks why it ended, never waits for a process stuck in its driver.
                let mut process = std::mem::replace(&mut state.process, Box::new(Reaped));
                drop(state);
                let until = Instant::now() + GRACE;
                while !process.ended() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(10));
                }
                if !process.ended() {
                    process.kill();
                }
                process.reap();
                return;
            }
            match state.due {
                None => state = self.wake.wait_locked(state),
                Some((at, limit)) => {
                    let now = Instant::now();
                    if now >= at {
                        state.process.kill();
                        state.ended_after = Some(limit);
                        state.due = None;
                        // Then as one let go of: reaped once it has ended.
                        state.gone = true;
                        continue;
                    }
                    state = self.wake.wait_timeout_locked(state, at - now).0;
                }
            }
        }
    }

    fn due(&self, within: Option<Duration>) {
        self.state.locked().due = within.map(|w| (Instant::now() + w, w));
        self.wake.notify_all();
    }

    fn ended_after(&self) -> Option<Duration> {
        self.state.locked().ended_after
    }
}

/// A helper started, and the pipes to it. Ended when let go of, and when it does not answer in time ([`FIRST_ANSWER`], [`ANSWER`]).
pub struct Helper {
    input: Option<Box<dyn Write + Send>>,
    output: BufReader<Box<dyn Read + Send>>,
    watch: Arc<Watch>,
    /// It gave a picture already: its device is made.
    answered: bool,
    /// How long it has for its first answer and for the others.
    limits: (Duration, Duration),
    /// The size of the pictures it is to give: a picture of another size is not believed.
    px: Option<[u32; 2]>,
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
        let mut child = crate::children::start_new(&mut command, if watched { Duration::ZERO } else { orbiters_update::starts::FREE_WITHIN })?;
        // Ended with this process, even when it is killed or crashes: a helper stuck in its GPU device never reads that its input closed (R2).
        crate::worker::keep_with_service(&child);
        #[cfg(feature = "ram-study")]
        STUDY_PID.store(child.id(), std::sync::atomic::Ordering::Relaxed);
        let input = child.stdin.take().map(|i| Box::new(i) as Box<dyn Write + Send>);
        let output: Box<dyn Read + Send> = Box::new(child.stdout.take().ok_or_else(|| anyhow::anyhow!("no output from the helper"))?); // i18n: not shown (a log's line)
        Ok(Self::over(input, output, Box::new(child), (FIRST_ANSWER, ANSWER)))
    }

    /// A helper spoken to through `input` and `output`, ended through `process`, with `limits` for its first answer and the others.
    pub(crate) fn over(input: Option<Box<dyn Write + Send>>, output: Box<dyn Read + Send>, process: Box<dyn Stop>, limits: (Duration, Duration)) -> Self {
        Helper { input, output: BufReader::with_capacity(1 << 16, output), watch: Watch::start(process), answered: false, limits, px: None }
    }

    /// `step` on the pipes, ended with the helper if it takes longer than the helper has to answer.
    fn within<T>(&mut self, step: impl FnOnce(&mut Self) -> anyhow::Result<T>) -> anyhow::Result<T> {
        let limit = if self.answered { self.limits.1 } else { self.limits.0 };
        self.watch.due(Some(limit));
        let done = step(self);
        self.watch.due(None);
        match done {
            Err(e) => match self.watch.ended_after() {
                Some(after) => Err(anyhow::anyhow!("the background's helper gave nothing for {} s and was ended ({e:#})", after.as_secs_f32())), // i18n: not shown (a log's line)
                None => Err(e),
            },
            ok => ok,
        }
    }

    fn send(&mut self, request: &Request) -> anyhow::Result<()> {
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        self.within(|helper| {
            let input = helper.input.as_mut().ok_or_else(|| anyhow::anyhow!("the helper's input is closed"))?; // i18n: not shown (a log's line)
            input.write_all(&line)?;
            input.flush()?;
            Ok(())
        })
    }

    fn picture(&mut self) -> anyhow::Result<(Still, At)> {
        let picture = self.within(|helper| read_picture(&mut helper.output))?;
        self.answered = true;
        // A picture of another size than asked is not one of the sheet's: it would be laid stretched, or a texel off, over every part.
        if let Some(px) = self.px {
            anyhow::ensure!(picture.0.px == px, "a picture of {:?} for {:?}", picture.0.px, px); // i18n: not shown (a log's line)
        }
        Ok(picture)
    }

    /// The background at rest, as [`crate::appearance::still`] makes it.
    pub fn still(&mut self, look: &AppearanceSettings, mood: Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<Still> {
        self.px = Some(px);
        self.send(&Request::Still(Ask { look: look.clone(), mood: mood_number(mood), px, ppp, moving: false }))?;
        Ok(self.picture()?.0)
    }

    /// Its opening from its first frame ([`crate::appearance::Opening`]), to rest.
    pub fn open(&mut self, look: &AppearanceSettings, mood: Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<()> {
        self.px = Some(px);
        self.send(&Request::Open(Ask { look: look.clone(), mood: mood_number(mood), px, ppp, moving: false }))
    }

    /// Its opening from its first frame, then its scene going on moving for as long as frames are asked ([`At::Moving`]).
    pub fn open_moving(&mut self, look: &AppearanceSettings, mood: Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<()> {
        self.px = Some(px);
        self.send(&Request::Open(Ask { look: look.clone(), mood: mood_number(mood), px, ppp, moving: true }))
    }

    /// Asks for the opening's frame `t` seconds in, without waiting for it: the helper draws it while the frame before is being used ([`Helper::frame`] reads it).
    pub fn ask(&mut self, t: f64) -> anyhow::Result<()> {
        self.send(&Request::Next(t))
    }

    /// The opening's frame `t` seconds in, and where the opening is.
    pub fn next(&mut self, t: f64) -> anyhow::Result<(Still, At)> {
        self.ask(t)?;
        self.frame()
    }

    /// The frame asked for first and not read yet, and where the opening is.
    pub fn frame(&mut self) -> anyhow::Result<(Still, At)> {
        self.picture()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // Its input closed, it ends by itself; ended by its watch otherwise, after a moment. Nothing here waits for it.
        self.input = None;
        let mut state = self.watch.state.locked();
        state.due = None;
        state.gone = true;
        drop(state);
        self.watch.wake.notify_all();
    }
}

/// One picture of the background at rest, by a helper started for it and ended after it. Blocking: on a thread of its own.
pub fn still(look: &AppearanceSettings, mood: Mood, px: [u32; 2], ppp: f32) -> anyhow::Result<Still> {
    Helper::start()?.still(look, mood, px, ppp)
}

fn write_picture(out: &mut impl Write, still: &Still, at: At) -> std::io::Result<()> {
    let ground = still.ground.map_or(0, |c| 0x0100_0000 | (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32);
    for n in [still.px[0], still.px[1], at.number(), ground] {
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

fn read_picture(input: &mut impl Read) -> anyhow::Result<(Still, At)> {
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
    Ok((Still { rgba, px: [w, h], ground }, At::of(last)))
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
                Ok(still) => write_picture(&mut out, &still, At::Rest)?,
                Err(e) => write_error(&mut out, &e)?,
            },
            Request::Open(ask) => {
                match opening.as_mut() {
                    // The device of the last one, kept: a new one costs some hundreds of milliseconds.
                    Some(o) => o.restart(&ask.look, ask.px, ask.ppp),
                    None => match crate::appearance::Opening::new(&ask.look, mood_of(ask.mood), ask.px, ask.ppp) {
                        Ok(o) => opening = Some(o),
                        // Said at the next frame asked for.
                        Err(e) => no_opening = format!("{e:#}"),
                    },
                }
                if let Some(o) = opening.as_mut() {
                    o.keep_moving(ask.moving);
                }
            }
            Request::Next(t) => match opening.as_mut().map(|o| o.next(t).map(|(still, done)| (still, done, o.still_moves()))) {
                Some(Ok((still, done, moves))) => write_picture(&mut out, &still, if !done { At::Coming } else if moves { At::Moving } else { At::Rest })?,
                Some(Err(e)) => write_error(&mut out, &e)?,
                None => write_error(&mut out, &anyhow::anyhow!("{no_opening}"))?,
            },
        }
    }
    Ok(())
}

/// Helpers that stand in for this program in tests (review of nightly.64, R2): one that answers, one that hangs, one that writes half a header and keeps
/// its output open, one that never reads its input, one that ends at its first request, one that gives pictures of another size. In this process, over
/// pipes: what the watch ends is what a stuck process would hold.
#[cfg(test)]
pub(crate) mod stand_in {
    use super::*;
    use std::io::{PipeReader, PipeWriter};

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Acts {
        /// Answers every request: a still in grey 200, an opening's frames 10, 20, 30 (the third its last, or the first of those it goes on moving
        /// with: 40, 50 ...).
        Well,
        /// Takes its requests and never answers, its output open.
        Hangs,
        /// Answers this many pictures, then hangs.
        HangsAfter(u32),
        /// Writes 6 bytes of a header at its first picture, then hangs with its output open.
        HalfHeader,
        /// Never reads its input.
        Deaf,
        /// Ends at its first request.
        Crashes,
        /// Its pictures are a pixel wider than asked.
        WrongSize,
        /// Answers as [`Acts::Well`], with openings of [`LONG`] frames (a second at 60 a second).
        Long,
    }

    /// How many frames a long opening has.
    pub const LONG: u32 = 60;

    /// The grey of a still, and of an opening's frame `n` (from 0).
    pub const STILL: u8 = 200;
    pub fn frame_grey(n: u32) -> u8 {
        10 * (n % 19 + 1) as u8
    }
    /// How many frames an opening has.
    pub const FRAMES: u32 = 3;

    struct Ends {
        output: Option<PipeWriter>,
        input: Option<PipeReader>,
        killed: bool,
        ended: bool,
    }

    /// What the tests read of a stand-in: what it was asked, whether it was ended.
    #[derive(Default)]
    pub struct Seen {
        pub asked: Mutex<Vec<String>>,
        pub killed: std::sync::atomic::AtomicBool,
        /// It takes until this is off again to be ended (half a minute at most).
        pub slow_to_end: std::sync::atomic::AtomicBool,
    }

    struct Ender(Arc<(Mutex<Ends>, Condvar)>, Arc<Seen>);

    impl Stop for Ender {
        fn kill(&mut self) {
            let began = Instant::now();
            while self.1.slow_to_end.load(std::sync::atomic::Ordering::Relaxed) && began.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut ends = self.0.0.locked();
            (ends.output, ends.input, ends.killed) = (None, None, true);
            self.1.killed.store(true, std::sync::atomic::Ordering::Relaxed);
            self.0.1.notify_all();
        }
        fn ended(&mut self) -> bool {
            let ends = self.0.0.locked();
            ends.ended || ends.killed
        }
    }

    fn picture(w: &mut PipeWriter, px: [u32; 2], grey: u8, at: At) -> std::io::Result<()> {
        let still = Still { rgba: [grey, grey, grey, 255].repeat(px[0] as usize * px[1] as usize), px, ground: None };
        write_picture(w, &still, at)
    }

    /// A stand-in that `acts` so, with `limits` for its answers, and what it saw.
    pub fn helper(acts: Acts, limits: (Duration, Duration)) -> (Helper, Arc<Seen>) {
        let (from_us, to_it) = std::io::pipe().unwrap();
        let (from_it, to_us) = std::io::pipe().unwrap();
        let shared = Arc::new((Mutex::new(Ends { output: Some(to_us), input: Some(from_us), killed: false, ended: false }), Condvar::new()));
        let seen = Arc::new(Seen::default());
        let (here, saw) = (shared.clone(), seen.clone());
        std::thread::spawn(move || {
            let hang = |here: &Arc<(Mutex<Ends>, Condvar)>| {
                let mut ends = here.0.locked();
                while !ends.killed {
                    ends = here.1.wait_locked(ends);
                }
            };
            if acts == Acts::Deaf {
                return hang(&here);
            }
            let Some(input) = here.0.locked().input.take() else { return };
            let mut opening = ([0u32; 2], 0u32, false);
            let mut answered = 0u32;
            for line in BufReader::new(input).lines() {
                let Ok(line) = line else { break };
                saw.asked.locked().push(line.clone());
                let Ok(request) = serde_json::from_str::<Request>(&line) else { continue };
                let wanted = match request {
                    Request::Still(ask) => Some((ask.px, STILL, At::Rest)),
                    Request::Open(ask) => {
                        opening = (ask.px, 0, ask.moving);
                        None
                    }
                    Request::Next(_) => {
                        let (n, frames) = (opening.1, if acts == Acts::Long { LONG } else { FRAMES });
                        opening.1 += 1;
                        let at = if n + 1 < frames { At::Coming } else if opening.2 { At::Moving } else { At::Rest };
                        Some((opening.0, frame_grey(if opening.2 { n } else { n.min(frames - 1) }), at))
                    }
                };
                let Some((px, grey, at)) = wanted else { continue };
                let mut ends = here.0.locked();
                match acts {
                    Acts::Crashes => {
                        (ends.output, ends.ended) = (None, true);
                        return;
                    }
                    Acts::Hangs => continue,
                    Acts::HangsAfter(n) if answered >= n => continue,
                    Acts::HalfHeader => {
                        if let Some(w) = ends.output.as_mut() {
                            let _ = w.write_all(&[1, 2, 3, 4, 5, 6]);
                        }
                        continue;
                    }
                    _ => {}
                }
                let px = if acts == Acts::WrongSize { [px[0] + 1, px[1]] } else { px };
                if let Some(w) = ends.output.as_mut() {
                    let _ = picture(w, px, grey, at);
                }
                answered += 1;
            }
            let mut ends = here.0.locked();
            (ends.output, ends.ended) = (None, true);
        });
        let helper = Helper::over(Some(Box::new(to_it)), Box::new(from_it), Box::new(Ender(shared, seen.clone())), limits);
        (helper, seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::stand_in::{self, Acts};

    const QUICK: (Duration, Duration) = (Duration::from_millis(600), Duration::from_millis(300));

    /// Review of nightly.64, R2: a helper that does not answer is ended once its time is up, and what waited on it is let go with an error that says
    /// so, whichever way it hangs: no answer, half a header and its output kept open, its input never read, or after some pictures. Before, the thread
    /// waited for ever, and every picture and opening of the session with it.
    #[test]
    fn a_helper_that_does_not_answer_is_ended_and_what_waits_is_let_go() {
        let look = AppearanceSettings::default();
        for acts in [Acts::Hangs, Acts::HalfHeader, Acts::HangsAfter(1)] {
            let (mut helper, seen) = stand_in::helper(acts, QUICK);
            let began = Instant::now();
            let mut got = helper.still(&look, Mood::Idle, [8, 5], 1.0);
            if acts == Acts::HangsAfter(1) {
                assert!(got.is_ok(), "its first picture");
                got = helper.still(&look, Mood::Idle, [8, 5], 1.0);
            }
            let e = got.err().unwrap_or_else(|| panic!("{acts:?}: a picture"));
            assert!(began.elapsed() < Duration::from_secs(5), "{acts:?}: let go after {:?}", began.elapsed());
            assert!(seen.killed.load(std::sync::atomic::Ordering::Relaxed), "{acts:?}: ended");
            assert!(format!("{e:#}").contains("was ended"), "{acts:?}: {e:#}");
        }
        // Its input never read: what writes to it is let go too, once the pipe is full.
        let (mut helper, seen) = stand_in::helper(Acts::Deaf, QUICK);
        let began = Instant::now();
        let mut written = Ok(());
        for _ in 0..200_000 {
            written = helper.ask(0.5);
            if written.is_err() {
                break;
            }
        }
        assert!(written.is_err(), "a pipe nobody reads took all of it");
        assert!(began.elapsed() < Duration::from_secs(5), "let go after {:?}", began.elapsed());
        assert!(seen.killed.load(std::sync::atomic::Ordering::Relaxed));
    }

    /// The first answer has the time a helper takes to start (its process and GPU device); the next ones a frame's. A helper that answers is never ended.
    #[test]
    fn a_helper_that_answers_is_never_ended() {
        let look = AppearanceSettings::default();
        // A second for each answer after the first, less than it is left idle below.
        let (mut helper, seen) = stand_in::helper(Acts::Well, (FIRST_ANSWER, Duration::from_secs(1)));
        for _ in 0..3 {
            let still = helper.still(&look, Mood::Idle, [8, 5], 1.0).unwrap();
            assert_eq!((still.px, still.rgba[0]), ([8, 5], stand_in::STILL));
        }
        helper.open(&look, Mood::Idle, [8, 5], 1.0).unwrap();
        let frames: Vec<(u8, At)> = (0..stand_in::FRAMES).map(|n| helper.next(n as f64 * 0.1).map(|(f, at)| (f.rgba[0], at)).unwrap()).collect();
        assert_eq!(frames, vec![(10, At::Coming), (20, At::Coming), (30, At::Rest)]);
        helper.open_moving(&look, Mood::Idle, [8, 5], 1.0).unwrap();
        let frames: Vec<At> = (0..stand_in::FRAMES + 3).map(|n| helper.next(n as f64 * 0.1).unwrap().1).collect();
        assert_eq!(frames, vec![At::Coming, At::Coming, At::Moving, At::Moving, At::Moving, At::Moving], "kept moving once come in");
        // Idle between requests for longer than its time to answer: nothing is due then.
        std::thread::sleep(Duration::from_millis(1300));
        assert!(helper.still(&look, Mood::Idle, [8, 5], 1.0).is_ok());
        drop(helper);
        assert!(!seen.killed.load(std::sync::atomic::Ordering::Relaxed), "ended though it answered");
    }

    /// A helper that ends (a crash) says so at once; one that gives a picture of another size than asked is not believed (the dashboard's picture
    /// was checked by its length alone).
    #[test]
    fn a_crashed_helper_or_a_picture_of_another_size_is_an_error() {
        let look = AppearanceSettings::default();
        // A minute to answer: an error long before it is the end's own, not the watch's.
        let (mut helper, _) = stand_in::helper(Acts::Crashes, (Duration::from_secs(60), Duration::from_secs(60)));
        let began = Instant::now();
        assert!(helper.still(&look, Mood::Idle, [8, 5], 1.0).is_err());
        assert!(began.elapsed() < Duration::from_secs(10), "said at once, not at its time's end");
        let (mut helper, _) = stand_in::helper(Acts::WrongSize, (FIRST_ANSWER, ANSWER));
        let e = helper.still(&look, Mood::Idle, [8, 5], 1.0).err().expect("a picture of 9x5 for 8x5");
        assert!(format!("{e:#}").contains("[9, 5]"), "{e:#}");
        helper.open(&look, Mood::Idle, [8, 5], 1.0).unwrap();
        assert!(helper.next(0.0).is_err(), "an opening's frame of another size");
    }

    /// Let go of, a helper that does not end by itself is ended, without the one who let it go waiting for it.
    #[test]
    fn a_helper_let_go_of_is_ended_without_waiting_for_it() {
        let (helper, seen) = stand_in::helper(Acts::Deaf, QUICK);
        // Its end is held up until the drop has returned.
        seen.slow_to_end.store(true, std::sync::atomic::Ordering::Relaxed);
        let began = Instant::now();
        drop(helper);
        assert!(began.elapsed() < Duration::from_secs(10), "the drop waited {:?}", began.elapsed());
        assert!(!seen.killed.load(std::sync::atomic::Ordering::Relaxed), "let go of before it ended");
        seen.slow_to_end.store(false, std::sync::atomic::Ordering::Relaxed);
        let until = Instant::now() + Duration::from_secs(20);
        while !seen.killed.load(std::sync::atomic::Ordering::Relaxed) {
            assert!(Instant::now() < until, "never ended");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A real process that never answers (Windows' PowerShell asleep, its output open): ended by the watch, its pipe closes and the read is let go.
    #[cfg(windows)]
    #[test]
    fn a_real_process_that_never_answers_is_ended() {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", "Start-Sleep -Seconds 60"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let Ok(mut child) = command.spawn() else { return };
        let input = child.stdin.take().map(|i| Box::new(i) as Box<dyn Write + Send>);
        let output: Box<dyn Read + Send> = Box::new(child.stdout.take().unwrap());
        let mut helper = Helper::over(input, output, Box::new(child), QUICK);
        let began = Instant::now();
        let e = helper.still(&AppearanceSettings::default(), Mood::Idle, [8, 5], 1.0).err().expect("no picture from a sleeping process");
        assert!(began.elapsed() < Duration::from_secs(10), "let go after {:?}", began.elapsed());
        assert!(format!("{e:#}").contains("was ended"), "{e:#}");
    }

    /// What the helper writes is read back as it was: a picture with its brightest, the last frame's mark, and an error's words.
    #[test]
    fn a_picture_and_an_error_go_through_the_pipe_as_they_were() {
        let still = Still { rgba: (0..3 * 2 * 4).map(|i| i as u8).collect(), px: [3, 2], ground: Some(Color32::from_rgb(10, 20, 30)) };
        let mut pipe = Vec::new();
        write_picture(&mut pipe, &still, At::Rest).unwrap();
        write_picture(&mut pipe, &Still { ground: None, ..Still { rgba: still.rgba.clone(), px: still.px, ground: None } }, At::Coming).unwrap();
        write_picture(&mut pipe, &still, At::Moving).unwrap();
        write_error(&mut pipe, &anyhow::anyhow!("no device")).unwrap();
        let mut input = &pipe[..];
        let (a, last) = read_picture(&mut input).unwrap();
        assert_eq!((a.rgba, a.px, a.ground, last), (still.rgba.clone(), [3, 2], Some(Color32::from_rgb(10, 20, 30)), At::Rest));
        let (b, last) = read_picture(&mut input).unwrap();
        assert_eq!((b.ground, last), (None, At::Coming));
        assert_eq!(read_picture(&mut input).unwrap().1, At::Moving);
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
}
